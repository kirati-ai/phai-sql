//! What the engine has done since the process started, counted for the server's SHOW GLOBAL STATUS
//! (MySQL's names in brackets). Each counts what it says, as phai-sql does it; none is made up to
//! look like MySQL's.

use std::sync::atomic::{AtomicU64, Ordering};

/// Full scans of a table begun (Handler_read_first).
pub(crate) static FULL_SCANS: AtomicU64 = AtomicU64::new(0);
/// Rows read by full scans of a table (Handler_read_rnd_next).
pub(crate) static ROWS_SCANNED: AtomicU64 = AtomicU64::new(0);
/// Sorts done (Sort_scan).
pub(crate) static SORTS: AtomicU64 = AtomicU64::new(0);
/// Rows sorted (Sort_rows).
pub(crate) static SORT_ROWS: AtomicU64 = AtomicU64::new(0);
/// Sorts that went to disk and were merged from their runs there (Sort_merge_passes).
pub(crate) static SORT_MERGES: AtomicU64 = AtomicU64::new(0);
/// Results kept apart for a while: a subquery or window's rows, an UPDATE's or DELETE's picked
/// rows, a big sort (Created_tmp_tables).
pub(crate) static TMP_TABLES: AtomicU64 = AtomicU64::new(0);
/// Of those, the ones that went to a temporary file (Created_tmp_disk_tables).
pub(crate) static TMP_DISK_TABLES: AtomicU64 = AtomicU64::new(0);
/// Locks taken on a database file, each step up (Table_locks_immediate is these less the waits).
pub(crate) static LOCKS_TAKEN: AtomicU64 = AtomicU64::new(0);
/// Full scans of a table joined after the first (Select_full_join); of the first (Select_scan).
pub(crate) static FULL_JOINS: AtomicU64 = AtomicU64::new(0);
pub(crate) static FIRST_SCANS: AtomicU64 = AtomicU64::new(0);
/// Times a statement found a lock taken and waited for it (Table_locks_waited).
pub(crate) static LOCK_WAITS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn add(c: &AtomicU64, n: u64) {
    c.fetch_add(n, Ordering::Relaxed);
}

pub(crate) fn get(c: &AtomicU64) -> u64 {
    c.load(Ordering::Relaxed)
}
