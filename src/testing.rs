//! Fault injection for the crash test: after a set number of writes to files, the next write is
//! torn (half of it reaches the file) and every write and flush after it fails, as if the
//! power went out. Not for programs; the crash test drives it.

use std::cell::Cell;
use std::io;

thread_local! {
    /// Writes left before the crash; None: no crash planned.
    static LEFT: Cell<Option<u64>> = const { Cell::new(None) };
    static CRASHED: Cell<bool> = const { Cell::new(false) };
    static WRITES: Cell<u64> = const { Cell::new(0) };
    static SPILLS: Cell<u64> = const { Cell::new(0) };
}

/// Spills of a transaction's pages (into the file or the WAL) on this thread so far.
#[doc(hidden)]
pub fn spills() -> u64 {
    SPILLS.with(Cell::get)
}

pub(crate) fn spilled() {
    SPILLS.with(|s| s.set(s.get() + 1));
}

fn crashed() -> io::Error {
    io::Error::other("simulated power cut")
}

/// Plans a crash after `writes` more writes (None: none planned) and clears an earlier one.
#[doc(hidden)]
pub fn crash_after(writes: Option<u64>) {
    LEFT.with(|l| l.set(writes));
    CRASHED.with(|c| c.set(false));
    WRITES.with(|w| w.set(0));
}

/// Whether the planned crash happened.
#[doc(hidden)]
pub fn has_crashed() -> bool {
    CRASHED.with(Cell::get)
}

/// Writes to files since `crash_after` was called.
#[doc(hidden)]
pub fn writes() -> u64 {
    WRITES.with(Cell::get)
}

/// Whether fault injection is armed or has tripped on this thread: then a run of pages is
/// written a page at a time (`storage::write_run`), so a cut can land inside it.
pub(crate) fn is_active() -> bool {
    LEFT.with(|l| l.get().is_some()) || CRASHED.with(Cell::get)
}

pub(crate) fn before_write(buf: &mut &[u8]) -> io::Result<()> {
    if CRASHED.with(Cell::get) {
        return Err(crashed());
    }
    WRITES.with(|w| w.set(w.get() + 1));
    if let Some(left) = LEFT.with(Cell::get) {
        if left == 0 {
            // Torn: the first half reaches the file, then the power goes.
            CRASHED.with(|c| c.set(true));
            let half = buf.len() / 2;
            *buf = &buf[..half];
            return Ok(());
        }
        LEFT.with(|l| l.set(Some(left - 1)));
    }
    Ok(())
}

pub(crate) fn after_write() -> io::Result<()> {
    if CRASHED.with(Cell::get) {
        return Err(crashed());
    }
    Ok(())
}

pub(crate) fn before_other() -> io::Result<()> {
    if CRASHED.with(Cell::get) {
        return Err(crashed());
    }
    Ok(())
}


/// Renames a file, unless the power is already out. A rename counts as a write, so a cut can
/// land on it: then it doesn't happen.
pub(crate) fn rename(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    let mut one: &[u8] = &[0];
    before_write(&mut one)?;
    if has_crashed() {
        return Err(crashed());
    }
    std::fs::rename(from, to)
}

/// Deletes a file, unless the power is already out.
pub(crate) fn remove_file(path: &std::path::Path) -> io::Result<()> {
    before_other()?;
    std::fs::remove_file(path)
}

/// Writes a whole new file and flushes it, as one write (so a cut there tears it in half).
pub(crate) fn write_new_file(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    before_other()?;
    let mut f = std::fs::File::create(path)?;
    let mut buf = bytes;
    before_write(&mut buf)?;
    f.write_all(buf)?;
    after_write()?;
    before_other()?;
    f.sync_all()
}

/// A plain copy of an encrypted file, page by page (SQLCipher 4's 4 KB pages; the reserved bytes
/// stay), so that SQLite's own integrity_check can look at its B-trees. For tests.
#[doc(hidden)]
pub fn decrypt_copy(path: &std::path::Path, key: &crate::Key, dest: &std::path::Path) -> crate::Result<()> {
    use crate::file::crypt::{Codec, DEFAULT_PAGE_SIZE, SALT};
    let raw = std::fs::read(path)?;
    let ps = DEFAULT_PAGE_SIZE;
    if raw.len() < ps || raw.len() % ps != 0 {
        return Err(crate::Error::Corrupt(format!("{} isn't whole 4 KB pages", path.display())));
    }
    let codec = Codec::new(key, raw[..SALT].try_into().expect("16 bytes"), ps);
    let lock = crate::file::pager::lock_page(ps);
    let mut out = vec![0u8; raw.len()];
    for (i, (page, dst)) in raw.chunks(ps).zip(out.chunks_mut(ps)).enumerate() {
        let n = i as u32 + 1;
        if n == lock {
            dst.copy_from_slice(page);
        } else {
            codec.decrypt(n, page, dst)?;
        }
    }
    std::fs::write(dest, out)?;
    Ok(())
}
