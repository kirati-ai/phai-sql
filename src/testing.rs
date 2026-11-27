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


