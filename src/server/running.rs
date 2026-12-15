//! Which Phai SQL servers run on this computer, and where: so a program that connects to one
//! (Phai Database Studio's Add Connection) is told the address and never guesses it.
//!
//! phai-sql-server, once it listens, writes a note into a folder every program on the computer
//! can read ([`folder`]): one file per server, named for its port, holding its address, its data
//! folder and its process. A server that ends takes its note away ([`Announced`]'s drop); one that
//! is killed leaves it, so [`running`] believes no note: it connects to the address and reads the
//! server's greeting, keeps those that answer as Phai SQL, and takes the stale notes away.
//!
//! What if: the folder can't be written (no rights) - the server runs as before, unannounced; two
//! servers on the same port can't both listen, so the port names a note uniquely per address
//! family; a note's address is 0.0.0.0 or [::] (listening everywhere) - it is reached at the
//! loopback address of its family; another program answers on a stale note's port - its greeting
//! is not Phai SQL's, so it is not listed (and the note goes); a note's text is garbage or half
//! written - skipped; thousands of notes - each probed with a short timeout, at most
//! [`MAX_NOTES`] read.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// At most this many notes are read (a folder filled by something else stays cheap to look at).
pub const MAX_NOTES: usize = 64;

/// How long a note's server is given to answer.
const PROBE: Duration = Duration::from_millis(400);

/// A Phai SQL server running on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// Where to connect (a loopback address when the server listens everywhere).
    pub addr: SocketAddr,
    /// The folder of `.phdb` files it serves.
    pub dir: PathBuf,
    /// Its version, as its greeting says (`8.0.27-PhaiSQL-0.1.0`).
    pub version: String,
}

/// The folder the notes are kept in: `%ProgramData%\PhaiSQL\running` on Windows,
/// `$XDG_RUNTIME_DIR/phai-sql` (or the temp folder's `phai-sql-running`) elsewhere.
pub fn folder() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        base.join("PhaiSQL").join("running")
    }
    #[cfg(not(windows))]
    {
        match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
            Some(d) => PathBuf::from(d).join("phai-sql"),
            None => std::env::temp_dir().join("phai-sql-running"),
        }
    }
}

/// The note's file name for a server listening at `addr`.
fn note_name(addr: SocketAddr) -> String {
    match addr.ip() {
        IpAddr::V4(_) => format!("{}.txt", addr.port()),
        IpAddr::V6(_) => format!("{}-v6.txt", addr.port()),
    }
}

/// The server's note, taken away when this is dropped (the server ending).
#[derive(Debug)]
pub struct Announced(Option<PathBuf>);

impl Drop for Announced {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Writes the note of a server listening at `addr` serving `dir` into [`folder`]. Nothing is
/// written (and nothing fails) when the folder can't be.
pub fn announce(addr: SocketAddr, dir: &Path) -> Announced {
    Announced(announce_in(&folder(), addr, dir))
}

fn announce_in(folder: &Path, addr: SocketAddr, dir: &Path) -> Option<PathBuf> {
    std::fs::create_dir_all(folder).ok()?;
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let dir = dir.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let path = folder.join(note_name(addr));
    // Written whole, then put in place: a reader never sees half a note.
    let tmp = folder.join(format!(".{}.{}", note_name(addr), std::process::id()));
    std::fs::write(&tmp, format!("{addr}\n{dir}\n{}\n", std::process::id())).ok()?;
    std::fs::rename(&tmp, &path).or_else(|_| {
        let _ = std::fs::remove_file(&path);
        std::fs::rename(&tmp, &path)
    }).ok()?;
    Some(path)
}

/// The Phai SQL servers running on this computer, by port, each one answering now.
pub fn running() -> Vec<Running> {
    running_in(&folder())
}

fn running_in(folder: &Path) -> Vec<Running> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<Running> = Vec::new();
    for e in entries.flatten().take(MAX_NOTES) {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "txt") || e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let mut lines = text.lines();
        let (Some(addr), Some(dir)) = (lines.next().and_then(|a| a.trim().parse::<SocketAddr>().ok()), lines.next()) else { continue };
        let addr = reachable(addr);
        match greeting(addr) {
            Some(version) if version.contains("PhaiSQL") => {
                if !out.iter().any(|r| r.addr == addr) {
                    out.push(Running { addr, dir: PathBuf::from(dir.trim()), version });
                }
            }
            // Nothing answers there, or something else does: the note is stale.
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    out.sort_by_key(|r| (r.addr.port(), r.addr.is_ipv6()));
    out
}

/// A server listening everywhere is reached at its family's loopback address.
fn reachable(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), addr.port()),
        IpAddr::V6(ip) if ip.is_unspecified() => SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), addr.port()),
        _ => addr,
    }
}

/// The version a MySQL-protocol server at `addr` greets with (protocol 10's first packet), or
/// None when nothing answers as one in time.
fn greeting(addr: SocketAddr) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&addr, PROBE).ok()?;
    s.set_read_timeout(Some(PROBE)).ok()?;
    let mut head = [0u8; 4];
    s.read_exact(&mut head).ok()?;
    let len = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
    if !(2..=1024).contains(&len) {
        return None;
    }
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).ok()?;
    if body[0] != 10 {
        return None;
    }
    let end = body[1..].iter().position(|&b| b == 0)? + 1;
    String::from_utf8(body[1..end].to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-running-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// A server's note is found while it answers; a stale note (nothing there, or a server that
    /// isn't Phai SQL) is not listed and goes; garbage is skipped; the note goes with the guard.
    #[test]
    fn notes_found_and_stale_ones_gone() {
        let notes = scratch("notes");
        let data = scratch("data");
        let mut cfg = super::super::Config::new(&data);
        cfg.addr = "127.0.0.1:0".parse().unwrap();
        let server = super::super::Server::bind(cfg).unwrap();
        let addr = server.local_addr().unwrap();
        std::thread::spawn(move || server.run());
        let note = announce_in(&notes, addr, &data).unwrap();
        // A port nothing listens on (bound, then let go).
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        announce_in(&notes, dead, &data).unwrap();
        // Something that answers, but not as Phai SQL.
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let other_addr = other.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = other.accept() {
                use std::io::Write;
                let _ = c.write_all(&[11, 0, 0, 0, 10, b'8', b'.', b'0', b'.', b'2', b'7', 0, 1, 2, 3]);
            }
        });
        announce_in(&notes, other_addr, &data).unwrap();
        std::fs::write(notes.join("1.txt"), "not an address\n").unwrap();
        let found = running_in(&notes);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].addr, addr);
        assert!(found[0].version.contains("PhaiSQL"), "{}", found[0].version);
        assert_eq!(std::fs::canonicalize(&found[0].dir).unwrap(), std::fs::canonicalize(&data).unwrap());
        assert!(!notes.join(note_name(dead)).exists(), "the dead server's note went");
        assert!(!notes.join(note_name(other_addr)).exists(), "the other program's note went");
        drop(Announced(Some(note.clone())));
        assert!(!note.exists());
    }

    #[test]
    fn everywhere_is_reached_at_loopback() {
        assert_eq!(reachable("0.0.0.0:3307".parse().unwrap()), "127.0.0.1:3307".parse::<SocketAddr>().unwrap());
        assert_eq!(reachable("[::]:3307".parse().unwrap()), "[::1]:3307".parse::<SocketAddr>().unwrap());
        assert_eq!(reachable("192.168.1.5:3307".parse().unwrap()), "192.168.1.5:3307".parse::<SocketAddr>().unwrap());
    }
}
