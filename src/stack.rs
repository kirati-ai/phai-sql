//! How much of this thread's stack is left, so the recursive parts (the parser, the expression
//! compiler and evaluator) refuse a statement nested too deeply for the stack instead of
//! overflowing it, which aborts the whole program (a server too). SQLite's parser doesn't recurse:
//! it takes any number of parentheses and refuses only an expression tree deeper than 1000
//! ("Expression tree is too large"). Here each level costs stack, so what the thread's stack can't
//! hold is refused with Error::Unsupported, as the project's rule says. The server gives its
//! sessions a large stack (server::SESSION_STACK), so it goes as deep as SQLite in practice.

use crate::error::{Error, Result};
use std::cell::Cell;

/// What is kept free below the deepest check: the frames between two checks and the work after.
const RESERVE: usize = 64 * 1024;

/// What one level of an expression tree may cost the walks over it (compiling, evaluating, the
/// flat VM's compiler, dropping it), measured at well under 2 KB; with room kept for the rest.
/// The walks that check the stack themselves (the parser, `window::resolve_named`, compiling,
/// evaluating) refuse what doesn't fit whatever they cost; the others (`height`, `has_window`,
/// `has_agg`...) rely on this: in a debug build, whose frames are several times larger, they were
/// measured at up to 1.1 KB a level (2026-12-16). tests/deep_sql.rs tries every depth of a dozen
/// shapes of tree on a 1 MiB stack.
const PER_LEVEL: usize = 2560;
const KEPT: usize = 256 * 1024;

/// How tall an expression tree this thread's stack can carry through every walk over it: SQLite's
/// own limit (1000, SQLITE_MAX_EXPR_DEPTH) when there is room, less on a small stack.
pub(crate) fn expr_depth_limit() -> usize {
    let here = {
        let probe = 0u8;
        std::ptr::addr_of!(probe) as usize
    };
    match bounds() {
        Some(low) if here > low => ((here - low).saturating_sub(KEPT) / PER_LEVEL).min(1000),
        _ => 1000,
    }
}

thread_local! {
    /// The lowest address the stack may reach while a check still passes; 0 until worked out,
    /// 1 when this platform can't say (then nothing is checked).
    static FLOOR: Cell<usize> = const { Cell::new(0) };
}

/// Fails when less than RESERVE of this thread's stack is left.
#[inline]
pub(crate) fn check() -> Result<()> {
    let here = {
        let probe = 0u8;
        std::ptr::addr_of!(probe) as usize
    };
    let floor = FLOOR.with(|f| {
        if f.get() == 0 {
            f.set(bounds().map_or(1, |low| low + RESERVE));
        }
        f.get()
    });
    if here < floor {
        return Err(Error::Unsupported("the statement is nested too deeply for this thread's stack (SQLite takes it: run it on a thread with a larger stack)".into()));
    }
    Ok(())
}

/// The lowest address of this thread's stack.
#[cfg(windows)]
fn bounds() -> Option<usize> {
    use windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits;
    let (mut low, mut high) = (0usize, 0usize);
    // SAFETY: two writable usize out-parameters, as the function wants.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    (low != 0 && high > low).then_some(low)
}

/// The lowest address of this thread's stack.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn bounds() -> Option<usize> {
    // SAFETY: the attribute object is made by pthread_getattr_np, read, then destroyed; getrlimit
    // and getpid/gettid only fill or return numbers.
    unsafe {
        let mut attr: libc::pthread_attr_t = std::mem::zeroed();
        if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
            return None;
        }
        let (mut addr, mut size): (*mut libc::c_void, libc::size_t) = (std::ptr::null_mut(), 0);
        let ok = libc::pthread_attr_getstack(&attr, &mut addr, &mut size) == 0;
        libc::pthread_attr_destroy(&mut attr);
        if !ok || addr.is_null() || size == 0 {
            return None;
        }
        let high = addr as usize + size;
        // The main thread's stack grows on demand: musl reports only what is mapped so far (glibc
        // works it out from RLIMIT_STACK). Its real floor is the top less the limit; no limit, no
        // check.
        if libc::getpid() == libc::gettid() {
            let mut lim: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_STACK, &mut lim) != 0 || lim.rlim_cur == libc::RLIM_INFINITY {
                return None;
            }
            return Some(high.saturating_sub(lim.rlim_cur as usize));
        }
        Some(addr as usize)
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
fn bounds() -> Option<usize> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thread_with_room_passes() {
        assert!(super::check().is_ok());
        let r = std::thread::Builder::new().stack_size(4 << 20).spawn(|| super::check().is_ok()).unwrap().join().unwrap();
        assert!(r);
    }
}
