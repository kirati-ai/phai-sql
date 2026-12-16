//! The server's certificate (docs/cert/server.md), on the wire with no client program: what a
//! stranger may send before the password is checked and how much, that the answers don't tell
//! which users there are, and random packets before and after logging in that never bring a
//! session down. PHAI_FUZZ_ROUNDS sets how many rounds the fuzz tests run (PHAI_FUZZ_SEED to
//! repeat one).

use phai_sql::server::{set_password, set_user, Config, Server, UserRole};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Panics anywhere in this test program, the server's sessions included (each runs on a thread
/// of its own, where a panic would end only that session and go unseen).
static PANICS: AtomicUsize = AtomicUsize::new(0);

fn count_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.fetch_add(1, Ordering::SeqCst);
            before(info);
        }));
    });
}

/// A server on a free port: owner `phai` / `ลับ-123`, and `fz`, a guest with an empty password
/// and nothing granted.
fn start(name: &str, max_connections: usize) -> (PathBuf, u16) {
    count_panics();
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-cert-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    set_user(&dir, "fz", "", Some(UserRole::Guest)).unwrap();
    phai_sql::Database::create(dir.join("shop.phdb")).unwrap().execute("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT)", &[]).unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    cfg.max_connections = max_connections;
    cfg.login_timeout = Duration::from_secs(5);
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());
    (dir, port)
}

fn connect(port: u16) -> TcpStream {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s
}

/// One packet's payload, or None when the server closed the connection.
fn read_packet(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut head = [0u8; 4];
    s.read_exact(&mut head).ok()?;
    let len = usize::from(head[0]) | usize::from(head[1]) << 8 | usize::from(head[2]) << 16;
    let mut p = vec![0; len];
    s.read_exact(&mut p).ok()?;
    Some(p)
}

fn packet(seq: u8, payload: &[u8]) -> Vec<u8> {
    let n = payload.len();
    let mut p = vec![n as u8, (n >> 8) as u8, (n >> 16) as u8, seq];
    p.extend_from_slice(payload);
    p
}

/// A handshake response (protocol 4.1, caching_sha2_password) for `user` with `answer`.
fn response(user: &str, answer: &[u8]) -> Vec<u8> {
    let caps: u32 = 0x200 | 0x8000 | 0x8_0000;
    let mut r = caps.to_le_bytes().to_vec();
    r.extend_from_slice(&(16u32 << 20).to_le_bytes());
    r.push(45);
    r.extend_from_slice(&[0; 23]);
    r.extend_from_slice(user.as_bytes());
    r.push(0);
    r.push(answer.len() as u8);
    r.extend_from_slice(answer);
    r.extend_from_slice(b"caching_sha2_password\0");
    r
}

/// The server's greeting read, then `user` with `answer`: the server's first reply.
fn login(port: u16, user: &str, answer: &[u8]) -> (TcpStream, Option<Vec<u8>>) {
    let mut s = connect(port);
    read_packet(&mut s).expect("greeting");
    s.write_all(&packet(1, &response(user, answer))).unwrap();
    let reply = read_packet(&mut s);
    (s, reply)
}

fn error_code(p: &[u8]) -> Option<u16> {
    (p.first() == Some(&0xff) && p.len() >= 3).then(|| u16::from_le_bytes([p[1], p[2]]))
}

/// Logged in as `fz` and asked COM_PING: the server still serves.
fn still_serving(port: u16) {
    let (mut s, reply) = login(port, "fz", b"");
    assert_eq!(reply.as_deref().and_then(|p| p.first()), Some(&0), "fz could not log in: {reply:?}");
    s.write_all(&packet(0, &[0x0e])).unwrap();
    assert_eq!(read_packet(&mut s).as_deref().and_then(|p| p.first()), Some(&0), "no answer to COM_PING");
}

struct Rng(u64);
impl Rng {
    fn seeded(what: &str) -> Rng {
        let seed = std::env::var("PHAI_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1
        });
        eprintln!("{what}: PHAI_FUZZ_SEED={seed}");
        Rng(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    /// Fewer than `most` random bytes.
    fn some(&mut self, most: usize) -> Vec<u8> {
        let n = self.below(most);
        self.bytes(n)
    }
}

fn rounds(default: usize) -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

/// Section 3 of the certificate: a handshake response bigger than 64 KB is refused before it is
/// taken, and the server goes on serving.
#[test]
fn a_login_packet_past_64_kb_is_refused() {
    let (_dir, port) = start("big-login", 8);
    let mut s = connect(port);
    read_packet(&mut s).expect("greeting");
    let t = Instant::now();
    // 16 MB announced; the server closes without waiting for any of it.
    let _ = s.write_all(&[0xff, 0xff, 0xff, 1]);
    let mut b = [0u8; 1];
    assert!(matches!(s.read(&mut b), Ok(0) | Err(_)), "the server kept the connection");
    assert!(t.elapsed() < Duration::from_secs(3), "closed only after {:?}", t.elapsed());
    still_serving(port);
}

/// More connections than max_connections: MySQL's 1040, before the handshake; a slot is given
/// back when a connection closes.
#[test]
fn too_many_connections_are_answered_1040() {
    let (_dir, port) = start("many", 2);
    let mut a = connect(port);
    let mut b = connect(port);
    read_packet(&mut a).expect("greeting");
    read_packet(&mut b).expect("greeting");
    let mut c = connect(port);
    let p = read_packet(&mut c).expect("an answer");
    assert_eq!(error_code(&p), Some(1040), "{p:?}");
    drop(a);
    // The slot comes back as the closed session's thread ends.
    let t = Instant::now();
    loop {
        let mut d = connect(port);
        let p = read_packet(&mut d).expect("an answer");
        if error_code(&p).is_none() {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "the slot never came back");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(b);
}

/// A wrong password and a user that isn't there: the same steps (the full authentication asked
/// for), the same words but the name, and the same wait of a second, so the answers don't tell
/// which users there are.
#[test]
fn a_wrong_password_and_an_unknown_user_answer_alike() {
    let (_dir, port) = start("alike", 8);
    for answer in [&b""[..], &[7u8; 32][..]] {
        let mut words = Vec::new();
        for user in ["phai", "ghost"] {
            let (mut s, first) = login(port, user, answer);
            // caching_sha2_password's "perform full authentication": the server hasn't seen this
            // user log in, or the empty password is not theirs.
            assert_eq!(first.as_deref(), Some(&[0x01, 0x04][..]), "{user}");
            // Outside TLS the password must come under the server's RSA key: random bytes are
            // a wrong one.
            let t = Instant::now();
            s.write_all(&packet(3, &[0x5a; 256])).unwrap();
            let reply = read_packet(&mut s).expect("an answer");
            assert_eq!(error_code(&reply), Some(1045), "{user}: {reply:?}");
            assert!(t.elapsed() >= Duration::from_millis(950), "{user} answered after {:?}", t.elapsed());
            words.push(String::from_utf8_lossy(&reply[9..]).replace(user, "USER"));
        }
        assert_eq!(words[0], words[1]);
    }
}

/// Section 1: a client asking for mysql_native_password is switched to caching_sha2_password
/// (AuthSwitchRequest: 0xfe, the plugin's name, the scramble), and a command the server doesn't
/// know (COM_BINLOG_DUMP) is answered 1047, the session going on.
#[test]
fn an_older_method_is_switched_and_an_unknown_command_refused() {
    let (_dir, port) = start("switch", 8);
    let mut s = connect(port);
    read_packet(&mut s).expect("greeting");
    let mut r = response("fz", &[1; 20]);
    let at = r.len() - b"caching_sha2_password\0".len();
    r.truncate(at);
    r.extend_from_slice(b"mysql_native_password\0");
    s.write_all(&packet(1, &r)).unwrap();
    let sw = read_packet(&mut s).expect("an answer");
    assert_eq!(sw[0], 0xfe, "{sw:?}");
    assert!(sw[1..].starts_with(b"caching_sha2_password\0"), "{sw:?}");
    // The empty password's answer, then logged in.
    s.write_all(&packet(3, b"")).unwrap();
    assert_eq!(read_packet(&mut s).as_deref().and_then(|p| p.first()), Some(&0));
    s.write_all(&packet(0, &[0x12, 0, 0, 0, 0])).unwrap();
    let p = read_packet(&mut s).expect("an answer");
    assert_eq!(error_code(&p), Some(1047), "{p:?}");
    s.write_all(&packet(0, &[0x0e])).unwrap();
    assert_eq!(read_packet(&mut s).as_deref().and_then(|p| p.first()), Some(&0), "no answer to COM_PING");
}

/// What a stranger's first packet reaches, the SQL rewrite and the binary parameters, in the
/// process: random and mutated input, never a panic (the same entry as fuzz/ mysql).
#[test]
fn fuzz_what_a_client_sends_first() {
    count_panics();
    let mut rng = Rng::seeded("fuzz_what_a_client_sends_first");
    let good = response("phai", &[1; 32]);
    let sql = b"SELECT a, `b`, 'c''d', 0x1f, ? FROM t WHERE x LIKE '%_' LIMIT 1, 2; SHOW TABLES; SET @@x = 1";
    let n = rounds(20_000);
    let before = PANICS.load(Ordering::SeqCst);
    for i in 0..n {
        let which = (i % 4) as u8;
        let mut data = vec![which];
        match rng.below(3) {
            0 => data.extend(rng.some(200)),
            1 => {
                // A good one with bytes changed, cut or grown.
                let mut base = if which & 1 == 1 { rng.bytes(64) } else if which == 2 { good.clone() } else { sql.to_vec() };
                for _ in 0..1 + rng.below(6) {
                    let at = rng.below(base.len());
                    base[at] = rng.next() as u8;
                }
                base.truncate(rng.below(base.len() + 1));
                data.extend(base);
            }
            _ => {
                let base = if which == 2 { good.clone() } else { sql.to_vec() };
                data.extend(base);
                data.extend(rng.some(16));
            }
        }
        let caught = std::panic::catch_unwind(|| phai_sql::server::fuzz_input(&data));
        assert!(caught.is_ok(), "panicked on {data:?}");
    }
    assert_eq!(PANICS.load(Ordering::SeqCst), before);
    eprintln!("{n} rounds");
}

/// Random packets on the wire, before logging in and after (every command byte, bodies random
/// or cut from good ones, prepared statements that exist and don't): no session panics, none
/// hangs, and the server serves the next client.
#[test]
fn fuzz_on_the_wire() {
    let (_dir, port) = start("wire", 64);
    let mut rng = Rng::seeded("fuzz_on_the_wire");
    let n = rounds(20_000) / 500;
    let before = PANICS.load(Ordering::SeqCst);
    let t = Instant::now();
    for round in 0..n.max(4) {
        let mut s = connect(port);
        read_packet(&mut s).expect("greeting");
        if round % 4 == 0 {
            // Before the password: a response mangled.
            let mut r = response(if rng.below(2) == 0 { "fz" } else { "phai" }, &rng.some(40));
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(r.len());
                r[at] = rng.next() as u8;
            }
            r.truncate(rng.below(r.len() + 1));
            let _ = s.write_all(&packet(1, &r));
            // Not waited for: a wrong login costs its second on the server, not here.
            continue;
        } else {
            s.write_all(&packet(1, &response("fz", b""))).unwrap();
            assert_eq!(read_packet(&mut s).as_deref().and_then(|p| p.first()), Some(&0), "fz could not log in");
            // Two statements to aim at, then random commands.
            let mut out = packet(0, b"\x16SELECT ?, length(?)");
            out.extend(packet(0, b"\x16SELECT * FROM shop.items WHERE id = ?"));
            for _ in 0..20 {
                let cmd = if rng.below(3) == 0 { rng.next() as u8 } else { [0x02, 0x03, 0x04, 0x09, 0x0e, 0x11, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1f][rng.below(14)] };
                let mut body = vec![cmd];
                if matches!(cmd, 0x17..=0x1c) && rng.below(2) == 0 {
                    // A statement id that is there (1 or 2), then the rest random.
                    body.extend_from_slice(&(1 + rng.below(2) as u32).to_le_bytes());
                }
                body.extend(rng.some(48));
                out.extend(packet(0, &body));
            }
            out.extend(packet(0, &[0x01]));
            let _ = s.write_all(&out);
        }
        // Everything the server says, to its close.
        let started = Instant::now();
        let mut sink = [0u8; 4096];
        loop {
            match s.read(&mut sink) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                    panic!("round {round}: the session hung for {:?}", started.elapsed())
                }
                Err(_) => break,
            }
        }
    }
    assert_eq!(PANICS.load(Ordering::SeqCst), before, "a session panicked");
    still_serving(port);
    eprintln!("{} connections in {:?}", n.max(4), t.elapsed());
}
