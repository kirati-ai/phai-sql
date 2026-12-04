//! phai-sql-server's unix socket (`--socket`): a client on this computer logs in over it and
//! asks a question, speaking MySQL's protocol by hand (the real clients are run on Windows, in
//! tests/server.rs, over TCP). Unix only.
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use phai_sql::server::{set_password, Config, Server};

fn read_packet(s: &mut UnixStream) -> (u8, Vec<u8>) {
    let mut h = [0u8; 4];
    s.read_exact(&mut h).unwrap();
    let mut p = vec![0u8; usize::from(h[0]) | usize::from(h[1]) << 8 | usize::from(h[2]) << 16];
    s.read_exact(&mut p).unwrap();
    (h[3], p)
}

fn write_packet(s: &mut UnixStream, seq: u8, p: &[u8]) {
    let mut out = vec![p.len() as u8, (p.len() >> 8) as u8, (p.len() >> 16) as u8, seq];
    out.extend_from_slice(p);
    s.write_all(&out).unwrap();
}

/// Logs in as `phai` with `password`, the way MySQL's clients do over a socket: an answer the
/// server can't check from memory, then (asked for the full authentication) the password itself.
/// Gives the connection and the server's last packet.
fn login(path: &PathBuf, password: &str) -> (UnixStream, Vec<u8>) {
    let mut s = UnixStream::connect(path).unwrap();
    let (_, hello) = read_packet(&mut s);
    assert_eq!(hello[0], 10, "protocol 10");
    assert!(hello.windows(21).any(|w| w == b"caching_sha2_password"));
    // CLIENT_LONG_PASSWORD | CLIENT_PROTOCOL_41 | CLIENT_SECURE_CONNECTION | CLIENT_PLUGIN_AUTH
    let caps: u32 = 0x1 | 0x200 | 0x8000 | 0x8_0000;
    let mut r = caps.to_le_bytes().to_vec();
    r.extend_from_slice(&(1u32 << 24).to_le_bytes());
    r.push(45);
    r.extend_from_slice(&[0; 23]);
    r.extend_from_slice(b"phai\0");
    r.push(32);
    r.extend_from_slice(&[0x5a; 32]);
    r.extend_from_slice(b"caching_sha2_password\0");
    write_packet(&mut s, 1, &r);
    let (seq, p) = read_packet(&mut s);
    if p != [0x01, 0x04] {
        return (s, p);
    }
    let mut pw = password.as_bytes().to_vec();
    pw.push(0);
    write_packet(&mut s, seq + 1, &pw);
    let (_, p) = read_packet(&mut s);
    (s, p)
}

#[test]
fn login_and_query_over_the_socket() {
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-socket", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    let path = dir.join("phai.sock");
    // Something that is not a socket is never removed.
    std::fs::write(&path, b"mine").unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    cfg.socket = Some(path.clone());
    assert!(Server::bind(cfg.clone()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    std::fs::remove_file(&path).unwrap();
    // A socket left by a server that stopped is.
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    let server = Server::bind(cfg.clone()).unwrap();
    // While this one listens, a second server doesn't take its socket away.
    assert!(Server::bind(cfg).is_err());
    std::thread::spawn(move || server.run());

    // A wrong password: refused, as from 'localhost'.
    let (_, p) = login(&path, "wrong");
    assert_eq!(p[0], 0xff);
    assert!(String::from_utf8_lossy(&p).contains("Access denied for user 'phai'@'localhost'"), "{}", String::from_utf8_lossy(&p));

    // The right one: OK, then a query and its answer.
    let (mut s, p) = login(&path, "ลับ-123");
    assert_eq!(p[0], 0x00, "{}", String::from_utf8_lossy(&p));
    write_packet(&mut s, 0, b"\x03SELECT 6 * 7");
    let (_, count) = read_packet(&mut s);
    assert_eq!(count, [1]);
    let mut row = None;
    for _ in 0..4 {
        let (_, p) = read_packet(&mut s);
        if p[0] != 0xfe && p.len() == 3 {
            row = Some(p);
        }
    }
    assert_eq!(row.unwrap(), [2, b'4', b'2']);
    // The password is now known from memory: the fast path answers the same connection again.
    write_packet(&mut s, 0, b"\x0e");
    let (_, p) = read_packet(&mut s);
    assert_eq!(p[0], 0x00);
    write_packet(&mut s, 0, b"\x01");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Under --require-tls a unix socket still logs in, as MySQL's require_secure_transport takes one:
/// only this computer reaches it (found in the VM, 2026-12-04: it was refused with 3159).
#[test]
fn the_socket_under_require_tls() {
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-socket-tls", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    let path = dir.join("phai.sock");
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    cfg.socket = Some(path.clone());
    cfg.require_tls = true;
    let server = Server::bind(cfg).unwrap();
    std::thread::spawn(move || server.run());
    let (mut s, p) = login(&path, "ลับ-123");
    assert_eq!(p[0], 0x00, "{}", String::from_utf8_lossy(&p));
    write_packet(&mut s, 0, b"\x01");
    let _ = std::fs::remove_dir_all(&dir);
}
