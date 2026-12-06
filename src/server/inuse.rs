//! Which databases the server's connections have open, so `DROP DATABASE` never takes a file
//! from under one of them.
//!
//! A connection takes an [`InUse`] before it opens a database file and keeps it while the
//! database is open (its `USE`, or a look into another database for a moment). `DROP DATABASE`
//! deletes the files only while it holds the same lock and no connection counts the file, so a
//! connection either opened the file first (and the drop is refused) or comes after it (and finds
//! no database).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// How many connections have each database file open, by `keys::id`.
static OPEN: Mutex<Option<HashMap<PathBuf, usize>>> = Mutex::new(None);

fn open() -> MutexGuard<'static, Option<HashMap<PathBuf, usize>>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// One connection's hold on a database file, given back when dropped.
pub(crate) struct InUse(PathBuf);

impl InUse {
    pub(crate) fn take(path: &Path) -> InUse {
        let id = super::keys::id(path);
        *open().get_or_insert_with(HashMap::new).entry(id.clone()).or_insert(0) += 1;
        InUse(id)
    }

    /// Whether this is the hold on database file `path`.
    pub(crate) fn is(&self, path: &Path) -> bool {
        self.0 == super::keys::id(path)
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let mut g = open();
        let m = g.get_or_insert_with(HashMap::new);
        if let Some(n) = m.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.0);
            }
        }
    }
}

/// How long DROP DATABASE waits for other connections to close the database.
const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Why a database's files were not deleted.
pub(crate) enum DropError {
    /// Another connection has it open.
    InUse,
    /// The file system refused (another program has it open, or no right to delete it).
    Io(std::io::Error),
}

/// Deletes database file `path` and the files beside it (`-wal`, `-shm`, `-journal`, then the
/// file itself, then `-keys`), unless a connection has it open. `before` runs first, under the
/// same lock (it counts the tables to report). The side files go first, so that a file another
/// program holds stops the drop before the database itself is gone.
pub(crate) fn drop_files<T>(path: &Path, before: impl FnOnce() -> T) -> Result<T, DropError> {
    // A connection that has it open is waited for, up to WAIT (as MySQL's DROP DATABASE waits
    // for the locks on it): one that has just closed may not have been seen to yet.
    let until = std::time::Instant::now() + WAIT;
    let g = loop {
        let g = open();
        if !g.as_ref().is_some_and(|m| m.get(&super::keys::id(path)).is_some_and(|n| *n > 0)) {
            break g;
        }
        drop(g);
        if std::time::Instant::now() >= until {
            return Err(DropError::InUse);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let r = before();
    let side = |ext: &str| PathBuf::from(format!("{}{ext}", path.display()));
    for p in [side("-wal"), side("-shm"), side("-journal"), path.to_path_buf(), side("-keys")] {
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(DropError::Io(e)),
        }
    }
    drop(g);
    super::keys::lock(path);
    Ok(r)
}
