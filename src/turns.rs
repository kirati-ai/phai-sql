//! Fair turns for writers inside one program. Connections of this program that want to write the
//! same file wait in one line, first come first served: the writer that just committed goes to the
//! back of the line instead of taking the lock again at once, and the one in front is woken the
//! moment the turn is handed over (no back-off sleep). The file's own locks are still taken as
//! before, so other programs (SQLite's among them) see the same lock protocol; the line only
//! decides which of this program's connections tries next.
//!
//! Readers and openers stand in the same line, but only after SHARED was refused once (a writer's
//! PENDING or EXCLUSIVE in rollback mode): first, they take SHARED and leave at once, so a reader
//! costs nothing while the file is free and waits only for the writers ahead of it when it is not
//! (database.rs, `wait_in_line`).
//!
//! What if:
//! - the same file is opened under two spellings: the key is the canonical path (the caller's);
//! - a writer panics, or its connection is dropped, holding a turn: [`Turn`]'s Drop leaves the line
//!   and wakes the next;
//! - a waiter's busy timeout runs out: it leaves the line (from wherever it stands) and gets Busy;
//! - thousands of files: a file's entry is removed when its line is empty;
//! - thousands of waiters on one file: each has its own Condvar and only the new front is woken, so
//!   a hand-over costs O(log n), not a wake-up of everyone.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// One file's line: tickets in the order they came, each with the Condvar its waiter sleeps on.
/// The first ticket holds the turn.
#[derive(Default)]
struct Line {
    queue: Mutex<BTreeMap<u64, Arc<Condvar>>>,
}

#[derive(Default)]
struct Lines {
    next: u64,
    map: HashMap<PathBuf, Arc<Line>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every line of this program. Lock order: this map, then a line's queue; never the other way.
fn lines() -> MutexGuard<'static, Lines> {
    static L: OnceLock<Mutex<Lines>> = OnceLock::new();
    lock(L.get_or_init(Default::default))
}

/// A place in a file's line; the turn once it is first. Dropping it leaves the line.
pub(crate) struct Turn {
    key: PathBuf,
    line: Arc<Line>,
    ticket: u64,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut l = lines();
        let mut q = lock(&self.line.queue);
        let was_first = q.first_key_value().is_some_and(|(t, _)| *t == self.ticket);
        q.remove(&self.ticket);
        if was_first {
            if let Some((_, cv)) = q.first_key_value() {
                cv.notify_one();
            }
        }
        if q.is_empty() && l.map.get(&self.key).is_some_and(|x| Arc::ptr_eq(x, &self.line)) {
            l.map.remove(&self.key);
        }
    }
}

/// Joins the line for `key` and waits up to `wait` to be first. None: the time ran out (the place
/// in the line is given up). `waited` is called once if it had to wait at all.
pub(crate) fn take(key: &Path, wait: Duration, waited: impl FnOnce()) -> Option<Turn> {
    let cv = Arc::new(Condvar::new());
    let turn = {
        let mut l = lines();
        let ticket = l.next;
        l.next += 1;
        let line = l.map.entry(key.to_path_buf()).or_default().clone();
        lock(&line.queue).insert(ticket, cv.clone());
        Turn { key: key.to_path_buf(), line, ticket }
    };
    let deadline = Instant::now().checked_add(wait);
    let mut waited = Some(waited);
    let mut q = lock(&turn.line.queue);
    loop {
        if q.first_key_value().is_some_and(|(t, _)| *t == turn.ticket) {
            drop(q);
            return Some(turn);
        }
        let now = Instant::now();
        let left = match deadline {
            Some(d) if now >= d => {
                drop(q);
                return None;
            }
            Some(d) => Some(d - now),
            None => None,
        };
        if let Some(f) = waited.take() {
            f();
        }
        q = match left {
            Some(left) => cv.wait_timeout(q, left).unwrap_or_else(|e| e.into_inner()).0,
            None => cv.wait(q).unwrap_or_else(|e| e.into_inner()),
        };
    }
}

/// How many files have a line now (for tests: empty lines are removed).
#[cfg(test)]
pub(crate) fn lines_open() -> usize {
    lines().map.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_come_first_served_and_lines_are_removed() {
        let key = Path::new("turns-test-a");
        let a = take(key, Duration::ZERO, || {}).expect("an empty line: first at once");
        // A second place can't be had at once, nor within a short wait.
        assert!(take(key, Duration::ZERO, || {}).is_none());
        let t0 = Instant::now();
        assert!(take(key, Duration::from_millis(30), || {}).is_none());
        assert!(t0.elapsed() >= Duration::from_millis(25));
        // Waiters are served in the order they came, each handed the turn when the one before leaves.
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut hs = Vec::new();
        for i in 0..4 {
            let o = order.clone();
            hs.push(std::thread::spawn(move || {
                let t = take(Path::new("turns-test-a"), Duration::from_secs(5), || {}).unwrap();
                o.lock().unwrap().push(i);
                std::thread::sleep(Duration::from_millis(2));
                drop(t);
            }));
            // Let each join the line before the next.
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(a);
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3]);
        assert!(!lines().map.contains_key(key), "an empty line is removed");
    }

    #[test]
    fn a_panic_holding_a_turn_hands_it_on() {
        let key = "turns-test-panic";
        let h = std::thread::spawn(move || {
            let _t = take(Path::new(key), Duration::ZERO, || {}).unwrap();
            panic!("on purpose");
        });
        assert!(h.join().is_err());
        assert!(take(Path::new(key), Duration::from_millis(100), || {}).is_some());
        let _ = lines_open();
    }
}
