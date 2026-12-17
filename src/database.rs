//! A database: its header, its schema, reading tables and indexes, and (stage 3) changing them in
//! transactions that reach the file through a rollback journal.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::error::{corrupt, Error, Result};
use crate::file::btree::Scan;
use crate::file::header::{Header, TextEncoding, MAGIC, PHAI_APPLICATION_ID};
use crate::file::pager::Pager;
use crate::file::{journal, record};
use crate::schema::{self, Affinity, Index, Table, View};
use crate::storage::{Lock, Storage};
pub use crate::file::crypt::Key;
pub use crate::file::wal::Mode as CheckpointMode;
use crate::value::Value;
pub use crate::sql::exec::QueryResult;

/// Bytes a sort holds in memory by default before spilling to disk: 64 MB.
pub const DEFAULT_TEMP_MEMORY: usize = 64 << 20;

/// Pages kept in memory by default: 2,000 (8 MB with 4 KB pages), whatever the file's size.
pub const DEFAULT_CACHE_PAGES: usize = 2000;

/// The SQLite version number phai-sql writes into the header of files it changes (offset
/// 96). It is the file format's version, which phai-sql follows.
const WRITER_VERSION: u32 = 3_046_001;

/// How long a statement waits by default for another program's lock before it gives up with
/// [`Error::Busy`]: 5 seconds.
pub const DEFAULT_BUSY_TIMEOUT_MS: u64 = 5000;

/// The waits between tries for a lock, as SQLite's busy handler waits, in milliseconds.
const DELAYS: [u64; 12] = [1, 2, 5, 10, 15, 20, 25, 25, 25, 50, 50, 100];

/// Waits a little before the next try for a lock; false once `timeout_ms` has gone by.
fn wait_more(start: Instant, tries: &mut usize, timeout_ms: u64) -> bool {
    let spent = start.elapsed().as_millis() as u64;
    if spent >= timeout_ms {
        return false;
    }
    let d = DELAYS[(*tries).min(DELAYS.len() - 1)].min(timeout_ms - spent);
    if *tries == 0 {
        crate::counters::add(&crate::counters::LOCK_WAITS, 1);
    }
    *tries += 1;
    std::thread::sleep(Duration::from_millis(d.max(1)));
    true
}

/// The key of this program's line for a file (crate::turns): its canonical path.
fn line_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// A reader or an opener that could not get SHARED at once takes a place in the line of this
/// program's writers of the file and waits to be first, what is left of `timeout_ms` since `start`.
/// Writers hand the turn on at once, so in rollback mode PENDING or EXCLUSIVE is held almost all
/// the time and a reader sleeping its back-off rarely met a moment to get in (1 to 5 reads a second
/// beside 4 writers, waits over a second). Once first, no writer of this program holds a write
/// lock: the caller tries again at once, keeps the place while another program's lock keeps it
/// out, and leaves the line as soon as it has SHARED, so readers take a moment each, never a
/// writer's whole turn. None: the time ran out. Some(None): storage that isn't a file has no line.
fn wait_in_line(key: Option<&Path>, start: Instant, timeout_ms: u64) -> Option<Option<crate::turns::Turn>> {
    let Some(key) = key else { return Some(None) };
    let left = Duration::from_millis(timeout_ms).saturating_sub(start.elapsed());
    crate::turns::take(key, left, || crate::counters::add(&crate::counters::LOCK_WAITS, 1)).map(Some)
}

/// A file operation tried again for a while when it fails the way Windows fails while a virus
/// scanner or the search indexer has the file open for a moment (access denied, sharing or lock
/// violation), as SQLite's os_win.c does.
/// Whether a -wal with frames lies beside the file.
#[cfg(any(windows, unix))]
fn wal_beside(path: &Path) -> bool {
    crate::storage::file_len(&side(path, "-wal")).is_some_and(|n| n > 32)
}

#[cfg(not(any(windows, unix)))]
fn wal_beside(_: &Path) -> bool {
    false
}

fn wrong_key() -> Error {
    Error::NotADatabase("the key is wrong, or this isn't an encrypted SQLCipher 4 file".into())
}

fn retry_io<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut tries = 0u64;
    loop {
        match f() {
            Err(e) if tries < 10 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25 * tries));
            }
            r => return r,
        }
    }
}

/// The rollback journal's modes (sqlite.org/pragma.html#pragma_journal_mode). WAL is kept apart,
/// in the pager.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum JournalMode {
    /// Deleted at each commit.
    Delete,
    /// Cut to nothing at each commit.
    Truncate,
    /// Kept, its header zeroed at each commit (so it isn't hot).
    Persist,
    /// None on disk: the originals are kept in memory only. A crash mid-commit can leave the
    /// file damaged, as in SQLite.
    Memory,
    /// No journal at all: the same here (ROLLBACK still works, from memory).
    Off,
}

/// Deletes a journal; one that is already gone is fine.
fn remove_journal(path: &Path) -> std::io::Result<()> {
    retry_io(|| match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    })
}

fn busy() -> Error {
    Error::Busy("another program is using the file".into())
}

/// Rolls back a transaction another program left cut off (a hot journal), as SQLite does on its
/// next read. Called holding SHARED. Ok(true): played back (the lock is SHARED again); Ok(false):
/// nothing to do; None: someone else holds a lock in the way, so try again later.
fn recover(storage: &dyn Storage, jpath: Option<&Path>) -> Result<Option<bool>> {
    let Some(jpath) = jpath else { return Ok(Some(false)) };
    let hot = |s: &dyn Storage| -> Result<bool> {
        // Almost always there is no journal: that is answered without opening anything.
        if !crate::storage::file_len(jpath).is_some_and(|l| l > 0) {
            return Ok(false);
        }
        let Ok(j) = crate::storage::FileStorage::open_read_only(jpath) else { return Ok(false) };
        // A journal is only hot when no one is in the middle of writing: its writer holds RESERVED.
        Ok(journal::is_hot(&j) && !s.reserved_elsewhere()?)
    };
    if !hot(storage)? {
        return Ok(Some(false));
    }
    if !storage.writable() {
        return Err(Error::Unsupported(
            "a transaction was cut off (a hot journal is beside it). Open it for writing, or with SQLite, to roll the transaction back".into(),
        ));
    }
    if !storage.lock(Lock::Exclusive)? {
        storage.unlock(Lock::Shared)?;
        return Ok(None);
    }
    let r = (|| -> Result<bool> {
        // Someone may have rolled it back between the look and the lock.
        let Ok(j) = crate::storage::FileStorage::open_read_only(jpath) else { return Ok(false) };
        if !journal::is_hot(&j) {
            return Ok(false);
        }
        journal::play_back(&j, storage, true)?;
        drop(j);
        remove_journal(jpath)?;
        Ok(true)
    })();
    storage.unlock(Lock::Shared)?;
    r.map(Some)
}

/// The tables, indexes and views, as sqlite_schema lists them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Schema {
    /// Behind Rc, so that a plan can hold a table without copying it.
    pub tables: Vec<Rc<Table>>,
    pub indexes: Vec<Rc<Index>>,
    pub views: Vec<View>,
    /// Triggers' names, their tables, and their CREATE TRIGGER text.
    pub triggers: Vec<(String, String, String)>,
}

/// A SAVEPOINT: its name, the file's pages then, the temporary database's, and the deferred
/// foreign key count then.
/// The attached files' pages then come last, each with its database.
pub(crate) type Savepoint = (String, crate::file::pager::Snapshot, Option<crate::file::pager::Snapshot>, i64, Vec<(Rc<Database>, crate::file::pager::Snapshot)>);

pub struct Database {
    /// Bytes a sort may hold in memory before it writes runs to a temporary file.
    temp_memory: Cell<usize>,
    pager: Pager,
    header: RefCell<Header>,
    schema: RefCell<Rc<Schema>>,
    /// The file's path, and its rollback journal's (none for storage that isn't a file).
    path: Option<PathBuf>,
    journal: Option<PathBuf>,
    /// What a commit does with the rollback journal (PRAGMA journal_mode, this connection's).
    jmode: Cell<JournalMode>,
    /// Why this database can't be written, if it can't.
    read_only: Option<String>,
    /// `PRAGMA cache_size`, as set (negative: KiB), as SQLite reports it.
    cache_size: Cell<i64>,
    /// The rowid of the last row an INSERT (not one inside a trigger) added, as SQLite's
    /// sqlite3_last_insert_rowid.
    pub(crate) last_rowid: Cell<i64>,
    /// sqlite3_changes and sqlite3_total_changes: the rows the last INSERT, UPDATE or DELETE
    /// changed (not its triggers'), and all such rows since the connection opened (trigger
    /// statements' and foreign key actions' too).
    pub(crate) changes: Cell<i64>,
    pub(crate) total_changes: Cell<i64>,
    /// Rows of rowid tables that UPDATEs (not ones inside triggers) wrote, and how many of them
    /// changed a value: counts that only grow, for the server's MySQL-style affected rows.
    pub(crate) update_rows: Cell<(u64, u64)>,
    /// Limits for this connection (an AI's, say): most rows per answer, and time per statement.
    max_rows: Cell<Option<usize>>,
    time_limit: Cell<Option<std::time::Duration>>,
    /// Safe mode, and the confirmation the person's program hands out for one DROP / ALTER /
    /// VACUUM (the token, and whether PRAGMA phai_confirm gave it).
    safe: Cell<bool>,
    confirm_token: RefCell<Option<String>>,
    confirmed: Cell<bool>,
    /// Who the audit log names; None: no audit log.
    audit: RefCell<Option<String>>,
    /// Who this connection is for: the person (all), or an AI or a guest (no writes, private
    /// columns masked; see sql/guard.rs).
    role: Cell<Role>,
    /// For an AI's or a guest's connection: the tables and views it may read (None: all).
    readable: RefCell<Option<Vec<String>>>,
    /// When this connection made each exact-match lookup of a private column, by column.
    lookups: RefCell<std::collections::HashMap<String, std::collections::VecDeque<Instant>>>,
    /// Calls of query / execute in progress: the limits are the outermost one's (the engine's
    /// own queries inside a statement don't count rows or start a deadline of their own).
    pub(crate) api_depth: Cell<u32>,
    /// Inside BEGIN ... COMMIT.
    explicit: Cell<bool>,
    /// The lock this connection holds on the file.
    held: Cell<Lock>,
    /// Reads in progress (a query running, a Rows not yet dropped): SHARED stays while any is.
    readers: Cell<u32>,
    /// How long to wait for another program's lock.
    busy_ms: Cell<u64>,
    /// PRAGMA journal_size_limit, as set (-1: no limit): kept and reported.
    journal_size_limit: Cell<i64>,
    /// Locks are kept once taken (SQLite's locking_mode = EXCLUSIVE).
    keep_locks: Cell<bool>,
    /// This program's line of writers for the file (crate::turns): the key (the canonical path,
    /// found at the first write) and the turn this connection holds while it writes.
    turn_key: std::cell::OnceCell<Option<PathBuf>>,
    turn: RefCell<Option<crate::turns::Turn>>,
    /// The engine's own queries inside a statement in progress (a DEFAULT worked out inside an
    /// INSERT): their end lowers no lock and ends no WAL write, which the statement still holds.
    inside: Cell<u32>,
    /// WAL frames that start a checkpoint after a commit.
    autocheckpoint: Cell<u32>,
    /// Bytes 24..44 of the header when this connection last read the file: the change counter,
    /// the size, the freelist and the schema cookie. Another program's commit changes them.
    seen: Cell<[u8; 20]>,
    /// The cache can't be trusted (a commit failed halfway): read everything again.
    stale: Cell<bool>,
    /// Statements already parsed, by their text.
    pub(crate) parsed: RefCell<std::collections::HashMap<String, Rc<Vec<crate::sql::ast::Stmt>>>>,
    /// SELECTs compiled, by their text, with the schema cookie they were compiled against
    /// (prepared statements, kept without being asked). Cleared whenever the schema is read again.
    plans: RefCell<std::collections::HashMap<String, (u32, Rc<crate::sql::exec::SelPlan>)>>,
    last_select: RefCell<Option<(String, u32, Rc<crate::sql::exec::SelPlan>)>>,
    /// What writing needs to know about each table, worked out once (cleared when the schema
    /// changes).
    pub(crate) memo: RefCell<std::collections::HashMap<String, Rc<dyn std::any::Any>>>,
    /// Compiled single-statement DML plans (INSERT / UPDATE / DELETE), keyed by SQL text with the
    /// schema cookie; `last_dml` caches the most recent statement for O(1) loop execution.
    pub(crate) dml_plans: RefCell<std::collections::HashMap<String, (u32, Rc<dyn std::any::Any>)>>,
    pub(crate) last_dml: RefCell<Option<(String, u32, Rc<dyn std::any::Any>)>>,
    /// INSERTs of written-out values by their text with the values masked (dml::mask_values):
    /// the key of their shape's kept plan, or None when that text isn't such an INSERT. Only
    /// what the text says: the plan itself is checked against the schema when it runs.
    pub(crate) literal_shapes: RefCell<std::collections::HashMap<String, Option<String>>>,
    /// `PRAGMA foreign_keys`: off by default, as in SQLite.
    pub(crate) fk_on: Cell<bool>,
    /// The main schema's tables in the order SQLite's hash keeps them in this connection (None:
    /// to be built from the schema, as SQLite reads it again).
    pub(crate) tbl_hash: RefCell<Option<crate::sql::dml::TblHash>>,
    /// The schema changed in this transaction (SQLite's DBFLAG_SchemaChange).
    pub(crate) schema_txn: Cell<bool>,
    /// PRAGMA analysis_limit.
    pub(crate) analysis_limit: Cell<i32>,
    /// sqlite_stat1 changed by a statement since SQLite would have read it.
    pub(crate) stat1_stale: Cell<bool>,
    /// Compiling the row pick of an UPDATE or DELETE (SQLite's WHERE_ONEPASS_DESIRED: no
    /// covering-index scan for it).
    pub(crate) dml_pick: Cell<u32>,
    /// How many triggers are running (RAISE() is only for them).
    pub(crate) in_trigger: Cell<u32>,
    /// While a trigger of main or of an attached file runs: its database's slot, where the names
    /// of its statements are found alone (SQLite's DbFixer); None for a TEMP trigger or none.
    pub(crate) fixed_names: Cell<Option<u8>>,
    /// Foreign key violations outstanding: of immediate keys in the statement running, and of
    /// deferred keys in the transaction (checked at COMMIT). See sql/fkey.rs.
    pub(crate) fk_statement: Cell<i64>,
    pub(crate) fk_deferred: Cell<i64>,
    /// SAVEPOINTs, oldest first: each name, the transaction's pages then, and the deferred
    /// foreign key count then.
    pub(crate) savepoints: RefCell<Vec<Savepoint>>,
    /// The transaction was started by a SAVEPOINT (releasing the outermost one commits it).
    pub(crate) savepoint_began: Cell<bool>,
    /// The rows of the last statement's RETURNING, for `query` to hand out.
    pub(crate) returned: RefCell<Option<QueryResult>>,
    /// The connection's temporary database (TEMP tables, views and their indexes), made in
    /// memory on first use with this file's page size and reserved bytes.
    temp: std::cell::OnceCell<Box<Database>>,
    /// This database's number in its connection, as SQLite numbers them (iDb): 0 main, 1 the
    /// temporary database, 2 and on the attached ones. Its tables carry it (`Table::db`).
    slot: Cell<u8>,
    /// The databases ATTACHed to this connection, in the order they came: slots 2, 3, ...
    /// (docs/attach.md). DETACH closes the gap and numbers the later ones again.
    attached: RefCell<Vec<Attached>>,
    /// The attached databases this connection began a read on, for the statement or the explicit
    /// transaction running; those reads end when this connection's own do (`unlock_if_idle`), as
    /// SQLite's read transaction on each database it used.
    att_reads: RefCell<Vec<Rc<Database>>>,
}

/// A database ATTACHed to a connection (docs/attach.md).
pub(crate) struct Attached {
    /// Its name in SQL (`aux` in `aux.t`), as written.
    pub(crate) name: String,
    /// The file as `PRAGMA database_list` gives it: the full path, '' for one in memory.
    pub(crate) file: String,
    /// The database itself: its own pager, locks, journal, schema and cache. A statement keeps
    /// a copy of the Rc while it runs, so a DETACH never frees what it still reads.
    pub(crate) db: Rc<Database>,
}

/// SQLite's SQLITE_LIMIT_ATTACHED.
pub(crate) const MAX_ATTACHED: usize = 10;

/// Who a connection is for (docs/blueprint.md, "AI agents and private data").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The person: everything.
    Owner,
    /// An AI agent: reads only, and private columns (`_phai_columns`) come back masked and can't
    /// be used in conditions, orders, groups, joins or expressions.
    Ai,
    /// A guest: the same limits as `Ai`.
    Guest,
}

/// One row of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// None for a WITHOUT ROWID table.
    pub rowid: Option<i64>,
    /// One value per column, in the table's column order.
    pub values: Vec<Value>,
}

#[cfg(any(windows, unix))]
fn side(path: &std::path::Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

impl Database {
    /// Opens a SQLite or `.phdb` file for reading.
    ///
    /// A file in WAL mode is read with the changes still in its `-wal` file, while other programs
    /// go on using it. Refused, with the reason: a file with a hot journal (a transaction that was
    /// cut off; opening it for writing rolls that back).
    #[cfg(any(windows, unix))]
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        Database::build(Box::new(crate::storage::FileStorage::open_read_only(path)?), DEFAULT_CACHE_PAGES, Some(path.to_path_buf()), None)
    }

    /// Opens an encrypted file (SQLCipher 4's format, 4 KB pages) for reading. A wrong key, or a
    /// changed or damaged page, is refused: nothing is read as data without its HMAC checked.
    #[cfg(any(windows, unix))]
    pub fn open_encrypted(path: impl AsRef<std::path::Path>, key: &Key) -> Result<Database> {
        let path = path.as_ref();
        Database::build(Box::new(crate::storage::FileStorage::open_read_only(path)?), DEFAULT_CACHE_PAGES, Some(path.to_path_buf()), Some(key))
    }

    /// Opens an encrypted file for reading and writing.
    #[cfg(any(windows, unix))]
    pub fn open_writable_encrypted(path: impl AsRef<std::path::Path>, key: &Key) -> Result<Database> {
        let path = path.as_ref();
        Database::build(Box::new(crate::storage::FileStorage::open_read_write(path)?), DEFAULT_CACHE_PAGES, Some(path.to_path_buf()), Some(key))
    }

    /// Copies the whole database into a new file at `dest` (which must not exist), encrypted with
    /// `key` or plain without one, as SQLCipher's sqlcipher_export does: each table made with its
    /// own CREATE statement and its rows copied with their rowids, then the indexes and views,
    /// the AUTOINCREMENT counters and the header's user_version and application_id. Tables
    /// phai-sql can't write yet (WITHOUT ROWID, virtual) are refused rather than left out.
    /// Triggers are made last, so the rows copied don't fire them.
    #[cfg(any(windows, unix))]
    pub fn export_to(&self, dest: impl AsRef<std::path::Path>, key: Option<&Key>) -> Result<()> {
        let schema = {
            let _read = self.begin_read()?;
            self.schema()
        };
        for t in schema.tables.iter() {
            if let Some(why) = &t.unsupported {
                return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
            }

        }
        let out = match key {
            Some(k) => Database::create_encrypted(dest.as_ref(), k)?,
            None => Database::create(dest.as_ref())?,
        };
        if let Err(e) = self.export_into(&out, &schema) {
            drop(out);
            let _ = std::fs::remove_file(dest.as_ref());
            return Err(e);
        }
        Ok(())
    }

    /// Copies everything into `out`, an empty database (export_to's work; VACUUM's too).
    fn export_into(&self, out: &Database, schema: &Schema) -> Result<()> {
        let header = self.header();
        let q = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
        out.execute("BEGIN", &[])?;
        let r = (|| -> Result<()> {
            for t in schema.tables.iter().filter(|t| !t.name.to_ascii_lowercase().starts_with("sqlite_")) {
                out.execute(&t.sql, &[])?;
                let cols: Vec<&str> = t.columns.iter().filter(|c| c.generated.is_none()).map(|c| c.name.as_str()).collect();
                let names: Vec<String> = cols.iter().map(|c| q(c)).collect();
                // A WITHOUT ROWID table has no rowid to keep.
                let (insert, select) = if t.without_rowid {
                    (format!("INSERT INTO {}({}) VALUES (?{})", q(&t.name), names.join(", "), ", ?".repeat(cols.len().saturating_sub(1))), format!("SELECT {} FROM {}", names.join(", "), q(&t.name)))
                } else {
                    (format!("INSERT INTO {}(rowid, {}) VALUES (?{})", q(&t.name), names.join(", "), ", ?".repeat(cols.len())), format!("SELECT rowid, {} FROM {}", names.join(", "), q(&t.name)))
                };
                let mut err = None;
                self.query_each(&select, &[], &mut |row| match out.execute(&insert, row) {
                    Ok(_) => true,
                    Err(e) => {
                        err = Some(e);
                        false
                    }
                })?;
                if let Some(e) = err {
                    return Err(e);
                }
            }
            for ix in schema.indexes.iter() {
                if let Some(sql) = &ix.sql {
                    out.execute(sql, &[])?;
                }
            }
            for v in schema.views.iter() {
                out.execute(&v.sql, &[])?;
            }
            // Triggers last: the rows copied above mustn't fire them.
            for (_, _, sql) in schema.triggers.iter() {
                out.execute(sql, &[])?;
            }
            if self.cached_table("sqlite_sequence").is_some() {
                for row in self.query("SELECT name, seq FROM sqlite_sequence", &[])?.rows {
                    out.execute("UPDATE sqlite_sequence SET seq = ?2 WHERE name = ?1", &row)?;
                }
            }
            // The header's numbers for programs: user_version and application_id.
            let (uv, app) = (header.user_version, header.application_id);
            out.pager.modify(1, |p| {
                p[60..64].copy_from_slice(&uv.to_be_bytes());
                if app != 0 {
                    p[68..72].copy_from_slice(&app.to_be_bytes());
                }
            })?;
            Ok(())
        })();
        match r {
            Ok(()) => out.execute("COMMIT", &[]).map(|_| ()),
            Err(e) => {
                let _ = out.execute("ROLLBACK", &[]);
                Err(e)
            }
        }
    }

    /// VACUUM (sqlite.org/lang_vacuum.html): the database copied, packed, into memory with the
    /// same page size, and its pages written back over this one as one transaction (journaled,
    /// or into the WAL), as SQLite copies its vacuumed file back. With `into`, the packed copy
    /// goes to that new file instead and this one is left as it is.
    pub(crate) fn vacuum(&self, into: Option<&str>) -> Result<()> {
        if self.explicit.get() {
            return Err(Error::Sql("cannot VACUUM from within a transaction".into()));
        }
        if self.readers.get() > 0 {
            return Err(Error::Sql("cannot VACUUM - SQL statements in progress".into()));
        }
        if self.pager.codec().is_some() {
            return Err(Error::Unsupported("VACUUM of an encrypted file (a later stage; rekey_file packs it too)".into()));
        }
        let schema = {
            let _read = self.begin_read()?;
            self.schema()
        };
        let h = self.header();
        if h.text_encoding != crate::file::header::TextEncoding::Utf8 {
            return Err(Error::Unsupported("VACUUM of a UTF-16 file (a later stage)".into()));
        }
        if h.largest_root != 0 {
            return Err(Error::Unsupported("VACUUM of an auto-vacuum file (a later stage)".into()));
        }
        let ps = self.pager.page_size();
        let out = Database::from_storage(Box::new(crate::storage::MemoryStorage::new(empty_file(ps, h.reserved))), DEFAULT_CACHE_PAGES)?;
        self.export_into(&out, &schema)?;
        let n = out.pager.page_count();
        let mut pages = (1..=n).map(|i| out.pager.page(i).map(|p| p.to_vec())).collect::<Result<Vec<_>>>()?;
        drop(out);
        if let Some(path) = into {
            // A new file: as the copy is, in rollback mode.
            let p = std::path::Path::new(path);
            if p.metadata().is_ok_and(|m| m.len() > 0) {
                return Err(Error::Sql("output file already exists".into()));
            }
            pages[0][18] = 1;
            pages[0][19] = 1;
            let f = crate::storage::FileStorage::create_new(p).or_else(|_| crate::storage::FileStorage::open_read_write(p))?;
            for (i, pg) in pages.iter().enumerate() {
                f.write_at(i as u64 * ps as u64, pg)?;
            }
            f.sync()?;
            return Ok(());
        }
        if let Err(e) = self.begin_write() {
            self.unlock_if_idle();
            return Err(e);
        }
        let r = (|| -> Result<()> {
            let old1 = self.pager.page(1)?.to_vec();
            {
                // The header as the file had it, but for what the copy changes: the size, the
                // freelist (none now), and the schema cookie (one up, as SQLite counts it).
                let p1 = &mut pages[0];
                let copy: Vec<u8> = p1[24..100].to_vec();
                p1[..100].copy_from_slice(&old1[..100]);
                p1[28..32].copy_from_slice(&copy[4..8]);
                p1[32..40].fill(0);
                // The schema format the copy was written in (4 lets 0 and 1 be stored as types 8
                // and 9), if newer than the file's.
                if copy[20..24] > old1[44..48] {
                    p1[44..48].copy_from_slice(&copy[20..24]);
                }
                let cookie = u32::from_be_bytes(old1[40..44].try_into().expect("4 bytes")).wrapping_add(1);
                p1[40..44].copy_from_slice(&cookie.to_be_bytes());
            }
            for (i, pg) in pages.into_iter().enumerate() {
                self.pager.put(i as u32 + 1, pg);
            }
            self.pager.set_page_count(n);
            self.commit()
        })();
        match r {
            Ok(()) => self.reload_schema(),
            Err(e) => {
                let _ = self.rollback();
                Err(e)
            }
        }
    }

    /// Encrypts a plain file where it is: exported into a new encrypted file, which then replaces
    /// it (a power cut leaves the old file or the new one). The file must be free (EXCLUSIVE).
    #[cfg(any(windows, unix))]
    pub fn encrypt_file(path: impl AsRef<std::path::Path>, key: &Key) -> Result<()> {
        Self::convert_file(path.as_ref(), None, Some(key))
    }

    /// Decrypts an encrypted file where it is, the same way.
    #[cfg(any(windows, unix))]
    pub fn decrypt_file(path: impl AsRef<std::path::Path>, key: &Key) -> Result<()> {
        Self::convert_file(path.as_ref(), Some(key), None)
    }

    #[cfg(any(windows, unix))]
    fn convert_file(path: &std::path::Path, from: Option<&Key>, to: Option<&Key>) -> Result<()> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".convert");
        let tmp = PathBuf::from(tmp);
        let _ = std::fs::remove_file(&tmp);
        {
            let db = match from {
                Some(k) => Database::open_writable_encrypted(path, k)?,
                None => Database::open_writable(path)?,
            };
            if db.pager.is_wal() {
                let (busy, log, done) = db.checkpoint_with(CheckpointMode::Truncate)?;
                // TRUNCATE answers (0, 0) when it worked, so the -wal itself is looked at too.
                if busy || log != done || wal_beside(path) {
                    return Err(Error::Busy("the WAL could not all be copied into the file first".into()));
                }
            }
            // Nobody else may have it open while it is copied and swapped.
            let s = db.pager.storage();
            if !s.lock(Lock::Exclusive)? {
                let _ = s.unlock(Lock::None);
                return Err(Error::Busy("other programs have the file open".into()));
            }
            db.held.set(Lock::Exclusive);
            let wal = db.pager.is_wal();
            s.unlock(Lock::Shared)?;
            db.held.set(Lock::Shared);
            db.export_to(&tmp, to)?;
            if wal {
                let t = match to {
                    Some(k) => Database::open_writable_encrypted(&tmp, k)?,
                    None => Database::open_writable(&tmp)?,
                };
                t.execute("PRAGMA journal_mode = WAL", &[])?;
            }
        }
        retry_io(|| crate::testing::rename(&tmp, path))?;
        Ok(())
    }

    /// Writes the whole encrypted file again under a new key (a new salt too), as after removing
    /// a person who could have kept the old file key. The WAL is copied in first, and the file must
    /// be free: no other connection (EXCLUSIVE). The pages go to a new file, flushed, which then
    /// replaces the old one, so a power cut leaves the old file or the new one, never half.
    #[cfg(any(windows, unix))]
    pub fn rekey_file(path: impl AsRef<std::path::Path>, old: &Key, new: &Key) -> Result<()> {
        use crate::file::crypt::Codec;
        let path = path.as_ref();
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".rekey");
        let tmp = PathBuf::from(tmp);
        {
            let db = Database::open_writable_encrypted(path, old)?;
            if db.pager.is_wal() {
                let (busy, log, done) = db.checkpoint_with(CheckpointMode::Truncate)?;
                // TRUNCATE answers (0, 0) when it worked, so the -wal itself is looked at too.
                if busy || log != done || wal_beside(path) {
                    return Err(Error::Busy("the WAL could not all be copied into the file first".into()));
                }
            }
            let s = db.pager.storage();
            let start = Instant::now();
            let mut tries = 0;
            while !s.lock(Lock::Exclusive)? {
                if !wait_more(start, &mut tries, db.busy_ms.get()) {
                    let _ = s.unlock(Lock::None);
                    return Err(Error::Busy("other programs have the file open".into()));
                }
            }
            db.held.set(Lock::Exclusive);
            let old_codec = db.pager.codec().ok_or_else(|| Error::Sql("the file isn't encrypted".into()))?;
            let ps = db.pager.page_size();
            let new_codec = Codec::new(new, Codec::new_salt()?, ps);
            let pages = (s.len()? / ps as u64) as u32;
            let out = crate::storage::FileStorage::open_or_create(&tmp)?;
            out.set_len(0)?;
            let (mut raw, mut plain) = (vec![0u8; ps], vec![0u8; ps]);
            for n in 1..=pages {
                s.read_at(u64::from(n - 1) * ps as u64, &mut raw)?;
                if n == crate::file::pager::lock_page(ps) {
                    out.write_at(u64::from(n - 1) * ps as u64, &raw)?;
                    continue;
                }
                old_codec.decrypt(n, &raw, &mut plain)?;
                out.write_at(u64::from(n - 1) * ps as u64, &new_codec.encrypted(n, &plain)?)?;
            }
            out.sync()?;
        }
        retry_io(|| crate::testing::rename(&tmp, path))?;
        Ok(())
    }

    /// Makes a new, empty encrypted `.phdb` (a SQLCipher 4 file: 4 KB pages, 80 bytes kept on each
    /// page for its IV and HMAC, a random salt) and opens it for writing. The file must not exist.
    #[cfg(any(windows, unix))]
    pub fn create_encrypted(path: impl AsRef<std::path::Path>, key: &Key) -> Result<Database> {
        use crate::file::crypt::{Codec, DEFAULT_PAGE_SIZE, RESERVE};
        let path = path.as_ref();
        let storage = crate::storage::FileStorage::create_new(path)?;
        let codec = Codec::new(key, Codec::new_salt()?, DEFAULT_PAGE_SIZE);
        storage.write_at(0, &codec.encrypted(1, &empty_file(DEFAULT_PAGE_SIZE, RESERVE as u8))?)?;
        storage.sync()?;
        drop(storage);
        Self::open_writable_encrypted(path, key)
    }

    /// Opens a SQLite or `.phdb` file for reading and writing. A transaction that was cut off
    /// (a hot journal beside the file) is rolled back first, as SQLite does.
    ///
    /// Other programs - SQLite among them - may use the file at the same time: phai-sql takes
    /// the same locks SQLite takes, so readers see whole transactions and one program writes at a
    /// time.
    #[cfg(any(windows, unix))]
    pub fn open_writable(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        Database::build(Box::new(crate::storage::FileStorage::open_read_write(path)?), DEFAULT_CACHE_PAGES, Some(path.to_path_buf()), None)
    }

    /// Makes a new, empty `.phdb` (a SQLite 3 file marked as Phai's) and opens it for writing.
    /// The file must not exist yet.
    #[cfg(any(windows, unix))]
    pub fn create(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        let storage = crate::storage::FileStorage::create_new(path)?;
        storage.write_at(0, &empty_file(4096, 0))?;
        storage.sync()?;
        drop(storage);
        Self::open_writable(path)
    }

    /// A new, empty database held in memory.
    pub fn in_memory() -> Result<Database> {
        Database::from_storage(Box::new(crate::storage::MemoryStorage::new(empty_file(4096, 0))), DEFAULT_CACHE_PAGES)
    }

    /// Opens a database on any storage, with a cache of `cache_pages` pages.
    pub fn from_storage(storage: Box<dyn Storage>, cache_pages: usize) -> Result<Database> {
        Database::build(storage, cache_pages, None, None)
    }

    /// Opens a database holding SHARED while it reads the header and the schema, after rolling
    /// back a cut-off transaction.
    fn build(storage: Box<dyn Storage>, cache_pages: usize, path: Option<PathBuf>, key: Option<&Key>) -> Result<Database> {
        #[cfg(any(windows, unix))]
        let jpath = path.as_deref().map(|p| side(p, "-journal"));
        #[cfg(not(any(windows, unix)))]
        let jpath: Option<PathBuf> = None;
        let start = Instant::now();
        let mut tries = 0;
        // A place in this program's line, taken only once SHARED was refused (see wait_in_line).
        let mut place: Option<Option<crate::turns::Turn>> = None;
        loop {
            if storage.lock(Lock::Shared)? {
                match recover(&*storage, jpath.as_deref()) {
                    Ok(Some(_)) => break,
                    Ok(None) => {}
                    Err(e) => {
                        storage.unlock(Lock::None)?;
                        return Err(e);
                    }
                }
                storage.unlock(Lock::None)?;
            }
            if place.is_none() {
                let key = path.as_deref().map(line_key);
                place = Some(wait_in_line(key.as_deref(), start, DEFAULT_BUSY_TIMEOUT_MS).ok_or_else(busy)?);
                continue;
            }
            if !wait_more(start, &mut tries, DEFAULT_BUSY_TIMEOUT_MS) {
                return Err(busy());
            }
        }
        drop(place);
        // read_open gives the storage back on failure only by dropping it, which unlocks.
        let db = Database::read_open(storage, cache_pages, path, jpath, key)?;
        db.held.set(Lock::Shared);
        db.unlock_if_idle();
        Ok(db)
    }

    fn read_open(storage: Box<dyn Storage>, cache_pages: usize, path: Option<PathBuf>, journal: Option<PathBuf>, key: Option<&Key>) -> Result<Database> {
        let len = storage.len()?;
        if len < 100 {
            return Err(Error::NotADatabase(format!("it is {len} bytes, shorter than a SQLite header")));
        }
        let mut h = [0u8; 100];
        // An encrypted file: the salt is its first 16 bytes; page 1 decrypted (its HMAC checked)
        // gives the header. If page 1 fails its check but a -wal lies beside the file, a power
        // cut may have torn it while a checkpoint copied it in (the salt, at the start, always
        // reaches the disk): the whole page 1 is then in the WAL, read below. An encrypted file
        // always has SQLCipher 4's 4 KB pages, so the WAL can be opened without the header.
        let mut torn = false;
        let codec = match key {
            Some(k) => {
                use crate::file::crypt::{Codec, DEFAULT_PAGE_SIZE, SALT};
                let mut raw = vec![0u8; DEFAULT_PAGE_SIZE];
                storage.read_at(0, &mut raw).map_err(|_| Error::NotADatabase("shorter than one encrypted page".into()))?;
                let codec = Codec::new(k, raw[..SALT].try_into().expect("16 bytes"), DEFAULT_PAGE_SIZE);
                let mut plain = vec![0u8; DEFAULT_PAGE_SIZE];
                match codec.decrypt(1, &raw, &mut plain) {
                    Ok(()) => h.copy_from_slice(&plain[..100]),
                    Err(_) if path.as_deref().is_some_and(wal_beside) => torn = true,
                    Err(_) => return Err(wrong_key()),
                }
                Some(Rc::new(codec))
            }
            None => {
                storage.read_at(0, &mut h)?;
                None
            }
        };
        let (mut header, file_pages) = if torn {
            let ps = crate::file::crypt::DEFAULT_PAGE_SIZE as u64;
            (None, u32::try_from(len / ps).map_err(|_| corrupt("more pages than a SQLite file can have"))?)
        } else {
            let header = Header::parse(&h)?;
            (Some(header.clone()), u32::try_from(len / u64::from(header.page_size)).map_err(|_| corrupt("more pages than a SQLite file can have"))?)
        };
        if file_pages == 0 {
            return Err(corrupt("the file is shorter than one page"));
        }
        let page_size = header.as_ref().map_or(crate::file::crypt::DEFAULT_PAGE_SIZE, |h| h.page_size as usize);
        let page_count = match &header {
            // A size in the header past the file's end is a damaged file, as SQLite takes it (in
            // WAL mode the WAL may hold the pages past it: its own count is used below; a
            // database that isn't a file has no WAL to hold them).
            Some(h) if h.page_count_valid() && h.page_count > file_pages && (!h.wal() || path.is_none()) => {
                return Err(corrupt(format!("the header says {} pages, the file holds {file_pages}", h.page_count)));
            }
            Some(h) if h.page_count_valid() => h.page_count,
            _ => file_pages,
        };
        let mut pager = Pager::new(storage, page_size, page_count, cache_pages);
        if let Some(c) = codec {
            pager.set_codec(c);
        }
        if let (true, Some(p)) = (header.as_ref().is_none_or(Header::wal), &path) {
            // WAL mode: the newest pages are in the -wal. Read through a snapshot of it.
            pager.set_wal(crate::file::wal::Wal::open(p, page_size)?);
            let start = Instant::now();
            let mut tries = 0;
            while !pager.wal_begin_read()? {
                if !wait_more(start, &mut tries, DEFAULT_BUSY_TIMEOUT_MS) {
                    return Err(busy());
                }
            }
            pager.reset(pager.wal_page_count().unwrap_or(page_count));
            // No frames in the WAL: the file's own size counts, as SQLite's does, and a header
            // saying more is damaged (found by cargo-fuzz: 6 million pages claimed in 1.5 KB).
            if pager.wal_page_count().is_none() && page_count > file_pages {
                return Err(corrupt(format!("the header says {page_count} pages, the file holds {file_pages}")));
            }
            let page1 = match pager.page(1) {
                Ok(p) => p,
                // Not in the WAL either: the key is wrong after all.
                Err(_) if torn => return Err(wrong_key()),
                Err(e) => return Err(e),
            };
            h.copy_from_slice(&page1[..100]);
            let parsed = Header::parse(&h)?;
            if torn && !parsed.wal() {
                return Err(wrong_key());
            }
            header = Some(parsed);
        }
        let header = header.expect("read from the file or the WAL");
        let read_only = if !pager.storage().writable() {
            Some("it was opened for reading only".to_string())
        } else {
            None
        };
        if pager.codec().is_some() && (header.page_size as usize != crate::file::crypt::DEFAULT_PAGE_SIZE || usize::from(header.reserved) != crate::file::crypt::RESERVE) {
            return Err(Error::Unsupported("an encrypted file with settings other than SQLCipher 4's defaults (4 KB pages, 80 reserved bytes)".into()));
        }
        if header.largest_root != 0 {
            pager.set_auto_vacuum(header.usable_size() as usize);
        }
        // The cache size a file suggests in its header (the old PRAGMA default_cache_size), as
        // SQLite takes it; otherwise SQLite's default is reported (-2000, 2,000 KiB) while
        // phai-sql keeps `cache_pages` pages.
        let cache_size = match header.default_cache_size.unsigned_abs() {
            0 => -2000,
            n => {
                pager.set_cache_pages(n as usize);
                i64::from(n)
            }
        };
        let schema = load_schema(&pager, &header)?;
        Ok(Database {
            temp_memory: Cell::new(DEFAULT_TEMP_MEMORY),
            pager,
            header: RefCell::new(header),
            schema: RefCell::new(Rc::new(schema)),
            path,
            journal,
            jmode: Cell::new(JournalMode::Delete),
            cache_size: Cell::new(cache_size),
            last_rowid: Cell::new(0),
            changes: Cell::new(0),
            total_changes: Cell::new(0),
            update_rows: Cell::new((0, 0)),
            max_rows: Cell::new(None),
            time_limit: Cell::new(None),
            safe: Cell::new(false),
            confirm_token: RefCell::new(None),
            confirmed: Cell::new(false),
            audit: RefCell::new(None),
            api_depth: Cell::new(0),
            role: Cell::new(Role::Owner),
            readable: RefCell::new(None),
            lookups: RefCell::new(std::collections::HashMap::new()),
            read_only,
            explicit: Cell::new(false),
            held: Cell::new(Lock::None),
            readers: Cell::new(0),
            busy_ms: Cell::new(DEFAULT_BUSY_TIMEOUT_MS),
            journal_size_limit: Cell::new(-1),
            keep_locks: Cell::new(false),
            turn_key: std::cell::OnceCell::new(),
            turn: RefCell::new(None),
            inside: Cell::new(0),
            autocheckpoint: Cell::new(1000),
            seen: Cell::new(h[24..44].try_into().expect("20 bytes")),
            stale: Cell::new(false),
            parsed: RefCell::new(std::collections::HashMap::new()),
            plans: RefCell::new(std::collections::HashMap::new()),
            last_select: RefCell::new(None),
            memo: RefCell::new(std::collections::HashMap::new()),
            dml_plans: RefCell::new(std::collections::HashMap::new()),
            last_dml: RefCell::new(None),
            literal_shapes: RefCell::new(std::collections::HashMap::new()),
            fk_on: Cell::new(false),
            tbl_hash: RefCell::new(None),
            schema_txn: Cell::new(false),
            analysis_limit: Cell::new(0),
            stat1_stale: Cell::new(false),
            dml_pick: Cell::new(0),
            in_trigger: Cell::new(0),
            fixed_names: Cell::new(None),
            fk_statement: Cell::new(0),
            fk_deferred: Cell::new(0),
            savepoints: RefCell::new(Vec::new()),
            savepoint_began: Cell::new(false),
            returned: RefCell::new(None),
            temp: std::cell::OnceCell::new(),
            slot: Cell::new(0),
            attached: RefCell::new(Vec::new()),
            att_reads: RefCell::new(Vec::new()),
        })
    }

    /// The file's header, read again if another program changed the file.
    pub fn header(&self) -> Header {
        self.refresh_quietly();
        self.header.borrow().clone()
    }

    pub(crate) fn cached_header(&self) -> std::cell::Ref<'_, Header> {
        self.header.borrow()
    }

    pub(crate) fn pager(&self) -> &Pager {
        &self.pager
    }

    pub(crate) fn schema(&self) -> Rc<Schema> {
        self.schema.borrow().clone()
    }

    /// The temporary database, made now if it isn't yet (see `temp`).
    pub(crate) fn temp_db(&self) -> &Database {
        self.temp.get_or_init(|| {
            let (ps, reserved) = {
                let h = self.header.borrow();
                (h.page_size as usize, h.reserved)
            };
            let db = Database::from_storage(Box::new(crate::storage::MemoryStorage::new(empty_file(ps, reserved))), DEFAULT_CACHE_PAGES).expect("an empty database in memory");
            db.set_slot(1);
            Box::new(db)
        })
    }

    /// Marks this database's tables with its number in the connection (`Table::db`).
    fn stamp(&self, s: &mut Schema) {
        let k = self.slot.get();
        if k != 0 {
            s.tables = s.tables.iter().map(|t| Rc::new(Table { temp: k == 1, db: k, ..(**t).clone() })).collect();
        }
    }

    /// Gives this database its number in the connection, its tables marked again.
    fn set_slot(&self, k: u8) {
        if self.slot.replace(k) != k {
            let mut s = (**self.schema.borrow()).clone();
            self.stamp(&mut s);
            *self.schema.borrow_mut() = Rc::new(s);
        }
    }

    /// What was worked out from names (plans, the tables' memo, the INSERT shapes) forgotten: an
    /// ATTACH or a DETACH may change which table a name means.
    fn forget_names(&self) {
        self.clear_plans();
        self.memo.borrow_mut().clear();
        self.literal_shapes.borrow_mut().clear();
    }

    /// Whether any database is attached to this connection.
    #[inline]
    pub(crate) fn has_attached(&self) -> bool {
        !self.attached.borrow().is_empty()
    }

    /// The attached databases, in slot order from 2: a copy a statement keeps while it runs.
    pub(crate) fn attached_dbs(&self) -> Vec<Rc<Database>> {
        let a = self.attached.borrow();
        if a.is_empty() {
            return Vec::new();
        }
        a.iter().map(|x| x.db.clone()).collect()
    }

    /// The attached databases' names and files, in slot order (PRAGMA database_list).
    pub(crate) fn attached_names(&self) -> Vec<(String, String)> {
        self.attached.borrow().iter().map(|a| (a.name.clone(), a.file.clone())).collect()
    }

    /// The slot of the database named so in SQL (case ignored): 0 main, 1 temp, 2 and on the
    /// attached ones. None: no such database.
    pub(crate) fn slot_named(&self, name: &str) -> Option<u8> {
        if name.eq_ignore_ascii_case("main") {
            return Some(0);
        }
        if name.eq_ignore_ascii_case("temp") {
            return Some(1);
        }
        self.attached.borrow().iter().position(|a| a.name.eq_ignore_ascii_case(name)).map(|i| (i + 2) as u8)
    }

    /// The name in SQL of the database in slot `k`: main, temp or an attached one's.
    pub(crate) fn slot_name(&self, k: u8) -> Option<String> {
        match k {
            0 => Some("main".into()),
            1 => Some("temp".into()),
            _ => self.attached.borrow().get(k as usize - 2).map(|a| a.name.clone()),
        }
    }

    /// The attached database in slot `k` (2 and on).
    /// This database's slot in the connection that has it: 0 main (or a file on its own), 1 the
    /// temporary one, 2 and on an attached one (whose tables carry it).
    pub(crate) fn slot(&self) -> u8 {
        self.slot.get()
    }

    pub(crate) fn attached_at(&self, k: u8) -> Option<Rc<Database>> {
        self.attached.borrow().get((k as usize).checked_sub(2)?).map(|a| a.db.clone())
    }

    /// The schema of the database in slot `k`, read again first if another program changed it.
    /// The temporary database's is made when asked for.
    pub(crate) fn schema_of(&self, k: u8) -> Option<Rc<Schema>> {
        match k {
            0 => Some(self.schema()),
            1 => Some(self.temp_db().schema()),
            _ => {
                let a = self.attached_at(k)?;
                self.touch_attached(&a);
                Some(a.schema())
            }
        }
    }

    /// A table of an attached database, by name: in slot order, the first that has it.
    fn attached_table(&self, name: &str) -> Option<Rc<Table>> {
        let find = |a: &Database| a.schema().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned();
        for a in self.attached_dbs() {
            if find(&a).is_none() {
                a.refresh_quietly();
            }
            if find(&a).is_some() {
                // Its read begun (its schema read again if it changed), then the table as it is now.
                self.touch_attached(&a);
                return find(&a);
            }
        }
        None
    }

    /// An attached database a statement is about to use: inside a read of this connection its
    /// own read begins (held until this connection's ends, its schema read again if another
    /// program changed it); outside one it only notices changes. A failure here (busy) shows
    /// again, with its error, when the statement reads the table (`read_attached`).
    fn touch_attached(&self, a: &Rc<Database>) {
        if self.readers.get() > 0 || self.explicit.get() {
            let _ = self.read_attached(a);
        } else {
            a.refresh_quietly();
        }
    }

    /// Begins a read on an attached database for the statement or the explicit transaction
    /// running, once: SHARED taken (waiting this connection's busy timeout), what another program
    /// changed noticed. It ends when this connection's own reads do.
    pub(crate) fn read_attached(&self, a: &Rc<Database>) -> Result<()> {
        if self.att_reads.borrow().iter().any(|d| Rc::ptr_eq(d, a)) {
            return Ok(());
        }
        a.busy_ms.set(self.busy_ms.get());
        let r = a.begin_read()?;
        std::mem::forget(r);
        self.att_reads.borrow_mut().push(a.clone());
        Ok(())
    }

    /// Whether this connection's statement or transaction began a read on that attached
    /// database (DETACH: "database X is locked").
    fn reading_attached(&self, a: &Rc<Database>) -> bool {
        self.att_reads.borrow().iter().any(|d| Rc::ptr_eq(d, a)) || a.readers.get() > 0
    }

    /// Ends the reads begun on attached databases (this connection's own have ended).
    fn end_attached_reads(&self) {
        if self.att_reads.borrow().is_empty() {
            return;
        }
        let reads = std::mem::take(&mut *self.att_reads.borrow_mut());
        for a in reads {
            a.readers.set(a.readers.get().saturating_sub(1));
            a.unlock_if_idle();
        }
    }

    /// ATTACH: opens `file` (a path, ':memory:' or '' for a new database in memory) as `name`
    /// (SQLite's attach.c, attachFunc).
    pub(crate) fn attach(&self, file: &str, name: &str) -> Result<()> {
        if self.attached.borrow().len() >= MAX_ATTACHED {
            return Err(Error::Sql(format!("too many attached databases - max {MAX_ATTACHED}")));
        }
        if self.slot_named(name).is_some() {
            return Err(Error::Sql(format!("database {name} is already in use")));
        }
        if self.pager.codec().is_some() {
            return Err(Error::Unsupported("ATTACH beside an encrypted file (SQLCipher attaches with the main file's key: a later stage)".into()));
        }
        let unable = || Error::Sql(format!("unable to open database: {file}"));
        let (db, shown) = if file.is_empty() || file == ":memory:" {
            let ps = self.header.borrow().page_size as usize;
            let db = Database::from_storage(Box::new(crate::storage::MemoryStorage::new(empty_file(ps, 0))), DEFAULT_CACHE_PAGES)?;
            (db, String::new())
        } else {
            let p = Path::new(file);
            let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
            let db = if full.exists() { Database::open_writable(&full) } else { Database::create(&full) };
            let db = db.map_err(|e| match e {
                Error::Io(_) => unable(),
                e => e,
            })?;
            (db, full.display().to_string())
        };
        if db.header.borrow().text_encoding != self.header.borrow().text_encoding && db.pager.page_count() > 0 && !db.schema().tables.is_empty() {
            return Err(Error::Sql("attached databases must use the same text encoding as main database".into()));
        }
        db.busy_ms.set(self.busy_ms.get());
        let k = (self.attached.borrow().len() + 2) as u8;
        db.set_slot(k);
        self.attached.borrow_mut().push(Attached { name: name.to_string(), file: shown, db: Rc::new(db) });
        self.forget_names();
        Ok(())
    }

    /// DETACH (attach.c, detachFunc): the database is let go once no statement holds it; the ones
    /// after it are numbered again.
    pub(crate) fn detach(&self, name: &str) -> Result<()> {
        // The temporary database is one only once it exists (attach.c skips a slot with no btree).
        let Some(k) = self.slot_named(name).filter(|&k| k != 1 || self.temp().is_some()) else {
            return Err(Error::Sql(format!("no such database: {name}")));
        };
        if k < 2 {
            return Err(Error::Sql(format!("cannot detach database {name}")));
        }
        let a = self.attached_at(k).expect("a slot found by name");
        if self.reading_attached(&a) || a.in_explicit() {
            return Err(Error::Sql(format!("database {name} is locked")));
        }
        self.attached.borrow_mut().remove(k as usize - 2);
        for (i, x) in self.attached.borrow().iter().enumerate() {
            x.db.set_slot((i + 2) as u8);
        }
        self.forget_names();
        Ok(())
    }

    /// The temporary database, if there is one.
    pub(crate) fn temp(&self) -> Option<&Database> {
        self.temp.get().map(|b| &**b)
    }

    /// The pages of a TEMP table (`temp`) or of the file's.
    pub(crate) fn pager_for(&self, temp: bool) -> &Pager {
        if temp { &self.temp_db().pager } else { &self.pager }
    }

    /// The schema of a table's own database (main's, temp's or an attached one's).
    pub(crate) fn schema_of_table(&self, t: &Table) -> Rc<Schema> {
        match t.db {
            0 => self.schema(),
            1 => self.temp_db().schema(),
            k if k == self.slot() => self.schema(),
            k => self.attached_at(k).map_or_else(|| Rc::new(Schema::default()), |a| a.schema()),
        }
    }

    /// The temporary database's schema (`temp`) or the file's.
    pub(crate) fn schema_for(&self, temp: bool) -> Rc<Schema> {
        if temp { self.temp_db().schema() } else { self.schema() }
    }

    /// Compiled SELECTs and DML plans forgotten (the temporary database's schema changed).
    pub(crate) fn clear_plans(&self) {
        self.plans.borrow_mut().clear();
        *self.last_select.borrow_mut() = None;
        self.dml_plans.borrow_mut().clear();
        *self.last_dml.borrow_mut() = None;
    }

    #[inline]
    pub(crate) fn schema_cookie(&self) -> u32 {
        self.header.borrow().schema_cookie
    }

    #[inline]
    pub(crate) fn audit_active(&self) -> bool {
        self.audit.borrow().is_some()
    }

    /// The statement's undo record, kept for both databases.
    pub(crate) fn begin_statement(&self) {
        self.pager.begin_statement();
        if let Some(t) = self.temp() {
            t.pager.begin_statement();
        }
        // Every attached file: the statement may begin changing one it has not changed yet.
        for a in self.attached.borrow().iter() {
            a.db.pager.begin_statement();
        }
    }

    pub(crate) fn end_statement(&self) {
        self.pager.end_statement();
        if let Some(t) = self.temp() {
            t.pager.end_statement();
        }
        for a in self.attached.borrow().iter() {
            a.db.pager.end_statement();
        }
    }

    pub(crate) fn undo_statement(&self) -> Result<()> {
        self.pager.undo_statement()?;
        if let Some(t) = self.temp() {
            t.pager.undo_statement()?;
            t.reload_schema()?;
        }
        for a in self.attached_dbs() {
            a.pager.undo_statement()?;
            if a.in_explicit() {
                a.reload_schema()?;
            }
        }
        Ok(())
    }

    /// The write lock for a change in slot `k` (docs/attach.md): main's for main and for a TEMP
    /// table (as before), unless an attached file is the one this transaction changes; an
    /// attached file's own, its read begun first. One file is changed per transaction: a second
    /// is refused clearly, before anything is written to it, until the super-journal (phase 3)
    /// lets several commit together.
    pub(crate) fn begin_write_in(&self, k: u8) -> Result<()> {
        let two = || Error::Unsupported("a transaction that changes more than one file (main and an attached one, or two attached ones: a later stage, docs/attach.md)".into());
        let changing = |me: Option<&Rc<Database>>| self.attached_dbs().into_iter().any(|a| a.pager.has_changes() && !me.is_some_and(|m| Rc::ptr_eq(m, &a)));
        match k {
            0 => {
                if changing(None) {
                    return Err(two());
                }
                self.begin_write()
            }
            1 => {
                if changing(None) {
                    return Ok(());
                }
                self.begin_write()
            }
            _ => {
                let a = self.attached_at(k).ok_or_else(|| Error::Sql("the database was detached while the statement ran".into()))?;
                if self.pager.has_changes() || changing(Some(&a)) {
                    return Err(two());
                }
                a.check_writable()?;
                self.read_attached(&a)?;
                if !a.in_explicit() {
                    a.busy_ms.set(self.busy_ms.get());
                    a.begin_write()?;
                    // Its locks stay until this connection's transaction ends (commit, rollback).
                    a.set_explicit(true);
                }
                Ok(())
            }
        }
    }

    /// The attached files this transaction changed, committed (one at most: begin_write_in).
    fn commit_attached(&self) -> Result<()> {
        for a in self.attached_dbs() {
            if a.in_explicit() {
                a.set_explicit(false);
                a.commit()?;
            }
        }
        Ok(())
    }

    /// The attached files this transaction changed or locked, rolled back.
    fn rollback_attached(&self) -> Result<()> {
        let mut r = Ok(());
        for a in self.attached_dbs() {
            if a.in_explicit() || a.pager.has_changes() {
                a.set_explicit(false);
                r = r.and(a.rollback());
            }
        }
        r
    }

    /// How many bytes a sort may hold in memory before it writes to a temporary file.
    pub fn set_temp_memory(&self, bytes: usize) {
        self.temp_memory.set(bytes);
    }

    pub fn temp_memory(&self) -> usize {
        self.temp_memory.get()
    }

    /// How long a statement waits for another program's lock before it fails with
    /// [`Error::Busy`] (SQLite's busy timeout). 0: don't wait.
    pub fn set_busy_timeout(&self, ms: u64) {
        self.busy_ms.set(ms);
    }

    pub fn busy_timeout(&self) -> u64 {
        self.busy_ms.get()
    }

    /// For a program that has the file to itself (SQLite's `PRAGMA locking_mode = EXCLUSIVE`):
    /// the first read takes SHARED and the first write EXCLUSIVE, and they are kept until this is
    /// turned off or the database is closed. Other programs may read until the first write, and
    /// can't afterwards. Each statement then skips taking the lock, looking for a hot journal
    /// (about 20 us on Windows) and checking the header, which is most of a lookup's time.
    pub fn set_exclusive_locking(&self, on: bool) {
        self.keep_locks.set(on);
        if !on {
            self.unlock_if_idle();
        }
    }

    // ------------------------------------------------------------ locks

    /// Starts a read: SHARED is taken (waiting for a writer that is committing) unless this
    /// connection holds a lock already, and what another program changed since the last read is
    /// noticed. The guard ends the read.
    pub(crate) fn begin_read(&self) -> Result<ReadGuard<'_>> {
        if !self.reading() {
            self.take_shared(true)?;
        }
        self.readers.set(self.readers.get() + 1);
        Ok(ReadGuard { db: self })
    }

    /// For the accessors that can't fail: notices other programs' changes if the file is free
    /// right now, else keeps what it knows.
    fn refresh_quietly(&self) {
        if !self.reading() && self.take_shared(false).is_ok() {
            self.unlock_if_idle();
        }
    }

    /// A read can go on as it is: SHARED held, and in WAL mode a read lock in the -shm too.
    fn reading(&self) -> bool {
        self.held.get() >= Lock::Shared && (!self.pager.is_wal() || self.pager.wal_reading())
    }

    /// Takes SHARED, rolls back a cut-off transaction, and reads the header again.
    fn take_shared(&self, wait: bool) -> Result<()> {
        let s = self.pager.storage();
        let start = Instant::now();
        let mut tries = 0;
        let timeout = if wait { self.busy_ms.get() } else { 0 };
        let had = self.held.get();
        if had == Lock::None {
            // A place in this program's line (see wait_in_line), unless this connection already
            // holds the turn as a writer.
            let mut place: Option<Option<crate::turns::Turn>> = if self.turn.borrow().is_some() { Some(None) } else { None };
            loop {
                if s.lock(Lock::Shared)? {
                    match recover(s, self.journal.as_deref()) {
                        Ok(Some(played)) => {
                            if played {
                                self.stale.set(true);
                            }
                            break;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            s.unlock(Lock::None)?;
                            return Err(e);
                        }
                    }
                    s.unlock(Lock::None)?;
                }
                if place.is_none() && wait {
                    place = Some(wait_in_line(self.line_key().map(|k| k.as_path()), start, timeout).ok_or_else(busy)?);
                    continue;
                }
                if !wait_more(start, &mut tries, timeout) {
                    return Err(busy());
                }
            }
            drop(place);
            self.held.set(Lock::Shared);
        }
        let r = self.notice_changes(start, &mut tries, timeout);
        if r.is_err() {
            self.pager.wal_end_read();
            if had == Lock::None && !self.pager.is_wal() {
                self.held.set(Lock::None);
                s.unlock(Lock::None)?;
            }
        }
        r
    }

    /// Holding SHARED: in WAL mode takes a read lock in the -shm as well (going into WAL mode if
    /// another program switched the file to it). Then compares what the file holds with what this
    /// connection last saw - the header's change counter in rollback mode, the wal-index in WAL
    /// mode - and if another program committed, the cached pages go and the header (and, if its
    /// cookie moved, the schema) is read again.
    fn notice_changes(&self, start: Instant, tries: &mut usize, timeout: u64) -> Result<()> {
        let s = self.pager.storage();
        let ps = self.pager.page_size();
        let file_count = |h: &Header| -> Result<u32> {
            let on_disk = (s.len()? / ps as u64) as u32;
            if h.page_count_valid() && h.page_count > on_disk && !h.wal() {
                return Err(corrupt(format!("the header says {} pages, the file holds {on_disk}", h.page_count)));
            }
            Ok(if h.page_count_valid() { h.page_count } else { on_disk })
        };
        if !self.pager.is_wal() {
            let h = self.file_header()?;
            let now: [u8; 20] = h[24..44].try_into().expect("20 bytes");
            if now == self.seen.get() && !self.stale.get() {
                return Ok(());
            }
            let header = Header::parse(&h)?;
            if header.page_size as usize != ps {
                return Err(Error::Unsupported("another program changed the file's page size (VACUUM): open it again".into()));
            }
            match (&self.path, header.wal()) {
                (Some(p), true) => {
                    // Another program switched the file to WAL mode.
                    self.pager.set_wal(crate::file::wal::Wal::open(p, ps)?);
                    self.stale.set(true);
                }
                _ => {
                    self.pager.reset(file_count(&header)?);
                    self.apply_header(header)?;
                    self.seen.set(now);
                    return Ok(());
                }
            }
        }
        while !self.pager.wal_begin_read()? {
            if !wait_more(start, tries, timeout) {
                return Err(busy());
            }
        }
        if !self.pager.wal_changed() && !self.stale.get() {
            return Ok(());
        }
        let count = match self.pager.wal_page_count() {
            Some(n) => n,
            None => file_count(&Header::parse(&self.file_header()?)?)?,
        };
        self.pager.reset(count);
        let header = Header::parse(self.pager.page(1)?[..100].try_into().expect("100 bytes"))?;
        if header.page_size as usize != ps {
            return Err(Error::Unsupported("another program changed the file's page size (VACUUM): open it again".into()));
        }
        self.apply_header(header)
    }

    /// The first 100 bytes of the file as they stand on the disk now (not the cache): decrypted
    /// for an encrypted file.
    fn file_header(&self) -> Result<[u8; 100]> {
        let s = self.pager.storage();
        let mut h = [0u8; 100];
        match self.pager.codec() {
            Some(c) => {
                let ps = self.pager.page_size();
                let (mut raw, mut plain) = (vec![0u8; ps], vec![0u8; ps]);
                s.read_at(0, &mut raw)?;
                c.decrypt(1, &raw, &mut plain)?;
                h.copy_from_slice(&plain[..100]);
            }
            None => s.read_at(0, &mut h)?,
        }
        Ok(h)
    }

    /// A header read again: kept, and the schema read again if its cookie moved.
    fn apply_header(&self, header: Header) -> Result<()> {
        let cookie_moved = header.schema_cookie != self.header.borrow().schema_cookie || self.stale.get();
        *self.header.borrow_mut() = header;
        if cookie_moved {
            *self.tbl_hash.borrow_mut() = None;
            self.stat1_stale.set(false);
            let h = self.header.borrow().clone();
            let mut s = load_schema(&self.pager, &h)?;
            self.stamp(&mut s);
            *self.schema.borrow_mut() = Rc::new(s);
            self.memo.borrow_mut().clear();
            self.plans.borrow_mut().clear();
            *self.last_select.borrow_mut() = None;
            self.dml_plans.borrow_mut().clear();
            *self.last_dml.borrow_mut() = None;
        }
        self.stale.set(false);
        Ok(())
    }

    /// Takes RESERVED before a statement changes anything: one writer at a time, readers still
    /// welcome.
    #[inline]
    pub(crate) fn begin_write(&self) -> Result<()> {
        if self.pager.is_wal() {
            if self.pager.wal_writing() {
                return Ok(());
            }
        } else if self.held.get() >= Lock::Reserved && self.pager.has_changes() {
            return Ok(());
        }
        let r = self.take_write_lock();
        if r.is_ok() {
            self.pager.set_spill_to(self.spill_target());
        }
        r
    }

    /// Where a transaction's pages go when they no longer fit in the cache: the rollback journal
    /// on disk takes their originals, or the WAL takes them as frames. With the journal in memory
    /// or none at all (and for a database that isn't a file) they stay in memory.
    fn spill_target(&self) -> crate::file::pager::SpillTo {
        use crate::file::pager::SpillTo;
        if self.pager.is_wal() {
            return SpillTo::Wal;
        }
        let on_disk = matches!(self.jmode.get(), JournalMode::Delete | JournalMode::Truncate | JournalMode::Persist);
        match &self.journal {
            Some(j) if on_disk && self.path.is_some() => SpillTo::Journal(j.clone()),
            _ => SpillTo::Off,
        }
    }

    fn take_write_lock(&self) -> Result<()> {
        if self.pager.is_wal() {
            return self.begin_wal_write();
        }
        let s = self.pager.storage();
        match self.held.get() {
            Lock::Reserved | Lock::Exclusive => return Ok(()),
            Lock::Shared => {
                // Already reading in this transaction. Waiting here could wait forever on a writer
                // that waits for this read to end, so (as SQLite does) it fails at once.
                let in_use = || Error::Busy("another program is writing; end this transaction and try again".into());
                if !self.take_turn(Instant::now(), false) {
                    return Err(in_use());
                }
                if s.lock(Lock::Reserved)? {
                    self.held.set(Lock::Reserved);
                    return Ok(());
                }
                self.release_turn();
                return Err(in_use());
            }
            Lock::None => {}
        }
        let start = Instant::now();
        if !self.take_turn(start, true) {
            return Err(busy());
        }
        let mut tries = 0;
        let r = (|| loop {
            self.take_shared(true)?;
            if s.lock(Lock::Reserved)? {
                self.held.set(Lock::Reserved);
                return Ok(());
            }
            s.unlock(Lock::None)?;
            self.held.set(Lock::None);
            if !wait_more(start, &mut tries, self.busy_ms.get()) {
                return Err(busy());
            }
        })();
        if r.is_err() {
            self.release_turn();
        }
        r
    }

    /// Takes this connection's turn among the program's writers of the file (crate::turns),
    /// waiting what is left of the busy timeout since `start` if `wait`. False: not in time.
    /// Storage that isn't a file has no line.
    fn take_turn(&self, start: Instant, wait: bool) -> bool {
        if self.turn.borrow().is_some() {
            return true;
        }
        let Some(key) = self.line_key() else { return true };
        let left = if wait { Duration::from_millis(self.busy_ms.get()).saturating_sub(start.elapsed()) } else { Duration::ZERO };
        match crate::turns::take(key, left, || crate::counters::add(&crate::counters::LOCK_WAITS, 1)) {
            Some(t) => {
                *self.turn.borrow_mut() = Some(t);
                true
            }
            None => false,
        }
    }

    /// The key of this program's line for the file (see line_key), found once; None for storage
    /// that isn't a file.
    fn line_key(&self) -> Option<&PathBuf> {
        self.turn_key.get_or_init(|| self.path.as_deref().map(line_key)).as_ref()
    }

    /// Hands the turn to the next writer once this connection holds no write lock.
    fn release_turn(&self) {
        if self.turn.borrow().is_some() && !self.pager.wal_writing() && self.held.get() < Lock::Reserved {
            self.turn.borrow_mut().take();
        }
    }

    /// In WAL mode a writer takes the -shm's WRITE lock, inside a read that must see the newest
    /// commit. A read begun for this statement is begun again when another program committed in
    /// between; one that an earlier statement of this transaction began fails at once (SQLite's
    /// BUSY_SNAPSHOT), since what it read may be out of date.
    fn begin_wal_write(&self) -> Result<()> {
        if self.pager.wal_writing() {
            return Ok(());
        }
        let start = Instant::now();
        if !self.take_turn(start, !self.reading()) {
            return Err(if self.reading() { Error::Busy("another program is writing; end this transaction and try again".into()) } else { busy() });
        }
        let r = self.wal_write_lock(start);
        if r.is_err() {
            self.release_turn();
        }
        r
    }

    /// begin_wal_write's tries for the -shm's WRITE lock, this connection's turn held.
    fn wal_write_lock(&self, start: Instant) -> Result<()> {
        use crate::file::wal::Start;
        let mut tries = 0;
        loop {
            let fresh = !self.reading();
            if fresh {
                self.take_shared(true)?;
            }
            let outcome = self.pager.wal_begin_write()?;
            match outcome {
                Start::Writing => return Ok(()),
                _ if !fresh => {
                    return Err(Error::Busy(match outcome {
                        Start::Stale => "another program changed the file since this transaction read it; end the transaction and try again".into(),
                        _ => "another program is writing; end this transaction and try again".into(),
                    }));
                }
                Start::Stale => self.pager.wal_end_read(),
                Start::Busy => {
                    self.pager.wal_end_read();
                    if !wait_more(start, &mut tries, self.busy_ms.get()) {
                        return Err(busy());
                    }
                }
            }
        }
    }

    /// Lowers the lock as far as what is still going on allows: nothing outside a transaction
    /// with no read in progress, SHARED while a read is. In WAL mode SHARED stays while the file is
    /// open, as SQLite's connections keep it (so the last one closing knows it is the last), and
    /// the read lock in the -shm goes when no read is in progress.
    pub(crate) fn unlock_if_idle(&self) {
        if self.explicit.get() || self.keep_locks.get() || self.inside.get() > 0 {
            return;
        }
        if !self.pager.has_changes() {
            self.pager.wal_end_write();
        }
        if self.readers.get() == 0 {
            self.pager.wal_end_read();
            self.end_attached_reads();
        }
        let to = if self.readers.get() > 0 || self.pager.is_wal() { Lock::Shared } else { Lock::None };
        if self.held.get() > to {
            let _ = self.pager.storage().unlock(to);
            self.held.set(to);
        }
        self.release_turn();
    }

    /// Runs a SELECT (or MySQL's SHOW TABLES / SHOW COLUMNS / DESCRIBE) and gives all its rows.
    /// `params` fill `?`, `?N`, `:name`, `@name` and `$name` in order.
    pub fn query(&self, sql: &str, params: &[Value]) -> Result<QueryResult> {
        if self.api_depth.get() == 0 && !self.restricted() && self.max_rows.get().is_none() {
            if let Some(plan) = {
                let b = self.last_select.borrow();
                b.as_ref().filter(|(s, _, _)| s == sql).map(|(_, _, p)| p.clone())
            } {
                let _read = self.begin_read()?;
                let cookie = self.header.borrow().schema_cookie;
                if self.last_select.borrow().as_ref().is_some_and(|(s, c, _)| s == sql && *c == cookie) {
                    if let Some(d) = self.time_limit.get() {
                        self.pager.set_deadline(Some(Instant::now() + d));
                    }
                    crate::sql::datetime::new_statement();
                    self.api_depth.set(1);
                    let mut rows = Vec::new();
                    let r = crate::sql::exec::run_plan_ref(self, &plan, params, &mut |row| {
                        rows.push(row.to_vec());
                        Ok(true)
                    });
                    self.api_depth.set(0);
                    if self.time_limit.get().is_some() {
                        self.pager.set_deadline(None);
                    }
                    r?;
                    return Ok(QueryResult { columns: plan.names_cloned(), rows });
                }
            }
        }
        let mut rows = Vec::new();
        let columns = self.query_each(sql, params, &mut |r| {
            rows.push(r.to_vec());
            true
        })?;
        Ok(QueryResult { columns, rows })
    }

    /// The plan the engine chose for a SELECT - how it reads each table (SCAN, SEARCH ... USING
    /// INDEX ...), what it sorts - a step a line with its depth in the plan's tree. The engine's
    /// own account, asked for apart from SQL: SQLite's `EXPLAIN QUERY PLAN` numbers its rows by
    /// bytecode this engine does not have, so that statement stays unsupported.
    pub fn query_plan(&self, sql: &str) -> Result<Vec<crate::sql::exec::PlanStep>> {
        match crate::sql::parser::parse(sql)? {
            crate::sql::ast::Stmt::Select(sel) => {
                let _read = self.begin_read()?;
                // An AI's or a guest's connection: a statement it may not run is not planned
                // either (its private columns' rule, as `query_each` checks it).
                if self.restricted() {
                    let labels = crate::sql::guard::Labels::load(self)?;
                    crate::sql::guard::check_select(self, &labels, &sel)?;
                }
                crate::sql::exec::plan_of(self, &sel)
            }
            _ => Err(Error::Unsupported("a plan is shown for SELECT only".into())),
        }
    }

    /// Runs a SELECT and hands each row to `f` as it is made, until `f` returns false. Gives the
    /// columns' names.
    pub fn query_each(&self, sql: &str, params: &[Value], f: &mut dyn FnMut(&[Value]) -> bool) -> Result<Vec<String>> {
        let outer = self.api_depth.get() == 0;
        // An AI's or a guest's connection: the statement checked against the private columns'
        // rule, and each of their values masked as the answer is made.
        let masks = if outer && self.restricted() {
            match crate::sql::parser::parse(sql)? {
                crate::sql::ast::Stmt::Select(sel) => {
                    let labels = crate::sql::guard::Labels::load(self)?;
                    let _read = self.begin_read()?;
                    let (masks, lookups) = crate::sql::guard::check_select(self, &labels, &sel)?;
                    // The owner's exception for exact-match lookups: at most so many a minute.
                    let now = Instant::now();
                    let mut done = self.lookups.borrow_mut();
                    for (col, limit) in &lookups {
                        let times = done.entry(col.clone()).or_default();
                        while times.front().is_some_and(|t| now.duration_since(*t) >= std::time::Duration::from_secs(60)) {
                            times.pop_front();
                        }
                        if times.len() >= *limit as usize {
                            return Err(Error::Sql(format!("this connection may not use private data that way: lookups of {col} are limited to {limit} a minute")));
                        }
                    }
                    for (col, _) in &lookups {
                        done.entry(col.clone()).or_default().push_back(now);
                    }
                    masks
                }
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let mut f = |row: &[Value]| -> bool {
            if masks.iter().all(Option::is_none) {
                return f(row);
            }
            let masked: Vec<Value> = row.iter().enumerate().map(|(i, v)| match masks.get(i) {
                Some(Some(m)) => m.apply(v),
                _ => v.clone(),
            }).collect();
            f(&masked)
        };
        let limit = self.max_rows.get().filter(|_| outer);
        let mut n = 0usize;
        let mut over = false;
        let mut counted = |row: &[Value]| {
            if limit.is_some_and(|m| n >= m) {
                over = true;
                return false;
            }
            n += 1;
            f(row)
        };
        if outer {
            self.pager.set_deadline(self.time_limit.get().map(|d| Instant::now() + d));
            crate::sql::datetime::new_statement();
        }
        self.api_depth.set(self.api_depth.get() + 1);
        let r = self.query_each_inner(sql, params, &mut counted);
        self.api_depth.set(self.api_depth.get() - 1);
        if outer {
            self.pager.set_deadline(None);
        }
        if over {
            return Err(Error::Sql(format!("the answer has more than {} rows, this connection's limit", limit.unwrap_or(0))));
        }
        r
    }

    /// Like `query_each`, without cloning the output column names when the caller already knows them.
    pub(crate) fn query_each_rows(&self, sql: &str, params: &[Value], f: &mut dyn FnMut(&[Value]) -> bool) -> Result<()> {
        let outer = self.api_depth.get() == 0;
        if outer && !self.restricted() && self.max_rows.get().is_none() {
            if let Some(plan) = {
                let b = self.last_select.borrow();
                b.as_ref().filter(|(s, _, _)| s == sql).map(|(_, _, p)| p.clone())
            } {
                let _read = self.begin_read()?;
                let cookie = self.header.borrow().schema_cookie;
                if self.last_select.borrow().as_ref().is_some_and(|(s, c, _)| s == sql && *c == cookie) {
                    self.pager.set_deadline(self.time_limit.get().map(|d| Instant::now() + d));
                    crate::sql::datetime::new_statement();
                    self.api_depth.set(1);
                    let r = crate::sql::exec::run_plan_ref(self, &plan, params, &mut |row| Ok(f(row)));
                    self.api_depth.set(0);
                    self.pager.set_deadline(None);
                    return r;
                }
            }
        }
        let _ = self.query_each(sql, params, f)?;
        Ok(())
    }

    fn query_each_inner(&self, sql: &str, params: &[Value], f: &mut dyn FnMut(&[Value]) -> bool) -> Result<Vec<String>> {
        // A SELECT run before goes straight to its kept plan: no parsing, no planning.
        if let Some(plan) = {
            let b = self.last_select.borrow();
            b.as_ref().filter(|(s, _, _)| s == sql).map(|(_, _, p)| p.clone())
        } {
            let _read = self.begin_read()?;
            let cookie = self.header.borrow().schema_cookie;
            if self.last_select.borrow().as_ref().is_some_and(|(s, c, _)| s == sql && *c == cookie) {
                return crate::sql::exec::run_plan(self, &plan, params, f);
            }
        }
        if self.plans.borrow().contains_key(sql) {
            let _read = self.begin_read()?;
            let cookie = self.header.borrow().schema_cookie;
            let kept = self.plans.borrow().get(sql).filter(|(c, _)| *c == cookie).map(|(_, p)| p.clone());
            if let Some(plan) = kept {
                *self.last_select.borrow_mut() = Some((sql.to_string(), cookie, plan.clone()));
                return crate::sql::exec::run_plan(self, &plan, params, f);
            }
        }
        let stmt = crate::sql::parser::parse(sql)?;
        if let crate::sql::ast::Stmt::Select(s) = &stmt {
            let _read = self.begin_read()?;
            let plan = crate::sql::exec::compile_select(self, s)?;
            // With a database attached, no plan is kept: another program may change that file's
            // schema, which this connection's cookie doesn't show (docs/attach.md).
            if self.has_attached() {
                return crate::sql::exec::run_plan(self, &plan, params, f);
            }
            let cookie = self.header.borrow().schema_cookie;
            let mut plans = self.plans.borrow_mut();
            if plans.len() >= 256 {
                plans.clear();
            }
            plans.insert(sql.to_string(), (cookie, plan.clone()));
            drop(plans);
            *self.last_select.borrow_mut() = Some((sql.to_string(), cookie, plan.clone()));
            return crate::sql::exec::run_plan(self, &plan, params, f);
        }
        // INSERT / UPDATE / DELETE ... RETURNING: run as a change, then its rows.
        if let crate::sql::ast::Stmt::Insert { returning: Some(_), .. } | crate::sql::ast::Stmt::Update { returning: Some(_), .. } | crate::sql::ast::Stmt::Delete { returning: Some(_), .. } = &stmt {
            crate::sql::dml::execute(self, sql, params)?;
            let r = self.returned.borrow_mut().take().unwrap_or(QueryResult { columns: Vec::new(), rows: Vec::new() });
            for row in &r.rows {
                if !f(row) {
                    break;
                }
            }
            return Ok(r.columns);
        }
        if let crate::sql::ast::Stmt::Pragma { schema, name, value } = &stmt {
            // A pragma may change how the file is opened (journal_mode): no read around it.
            let r = self.pragma_in(schema.as_deref(), name, value.as_deref())?;
            for row in &r.rows {
                if !f(row) {
                    break;
                }
            }
            return Ok(r.columns);
        }
        let _read = self.begin_read()?;
        crate::sql::exec::run_stmt(self, stmt, params, f)
    }

    /// A SELECT's result columns (name, and the affinity of a column taken straight from a
    /// table), without running it: None for any other statement. The plan is kept, so running
    /// the same text next costs no planning.
    pub(crate) fn describe(&self, sql: &str) -> Result<Option<Vec<(String, Option<crate::schema::Affinity>)>>> {
        Ok(self.describe_reading(sql)?.map(|(cols, _)| cols))
    }

    /// `describe`, handing over the read it was answered under: run inside it, the SELECT sees
    /// the schema its columns were described from, and starts no second read of its own (the
    /// server describes, then runs, every SELECT).
    pub(crate) fn describe_reading(&self, sql: &str) -> Result<Option<(Vec<(String, Option<crate::schema::Affinity>)>, ReadGuard<'_>)>> {
        if let Some((cookie, plan)) = self.plans.borrow().get(sql).cloned() {
            let read = self.begin_read()?;
            if cookie == self.header.borrow().schema_cookie {
                return Ok(Some((plan.columns(), read)));
            }
        }
        let stmt = crate::sql::parser::parse(sql)?;
        let crate::sql::ast::Stmt::Select(s) = &stmt else { return Ok(None) };
        let read = self.begin_read()?;
        let plan = crate::sql::exec::compile_select(self, s)?;
        let cols = plan.columns();
        let mut plans = self.plans.borrow_mut();
        if plans.len() >= 256 {
            plans.clear();
        }
        plans.insert(sql.to_string(), (self.header.borrow().schema_cookie, plan));
        Ok(Some((cols, read)))
    }

    /// Runs statements that change the database (CREATE, DROP, INSERT, UPDATE, DELETE, BEGIN,
    /// COMMIT, ROLLBACK), separated by `;`. Outside BEGIN ... COMMIT each statement is its own
    /// transaction. Gives how many rows the last statement changed.
    pub fn execute(&self, sql: &str, params: &[Value]) -> Result<usize> {
        let outer = self.api_depth.get() == 0;
        if outer {
            self.pager.set_deadline(self.time_limit.get().map(|d| Instant::now() + d));
            crate::sql::datetime::new_statement();
        }
        self.api_depth.set(self.api_depth.get() + 1);
        let r = crate::sql::dml::execute(self, sql, params);
        self.api_depth.set(self.api_depth.get() - 1);
        if outer {
            self.pager.set_deadline(None);
        }
        r
    }

    /// The rowid of the last row an INSERT on this connection added (0 before any), as SQLite's
    /// `sqlite3_last_insert_rowid`: rows added by triggers don't count.
    pub fn last_insert_rowid(&self) -> i64 {
        self.last_rowid.get()
    }

    // ------------------------------------------------------------ AI agents and private data

    /// At most `rows` rows per answer on this connection (None: no limit). A query that would
    /// give more fails with an error after that many, rather than handing a part over as if it
    /// were all.
    pub fn set_max_rows(&self, rows: Option<usize>) {
        self.max_rows.set(rows);
    }

    /// At most this long per statement on this connection (None: no limit). Checked as pages are
    /// read, so a runaway join or scan stops too; a statement stopped while writing is rolled
    /// back like any failed one.
    pub fn set_time_limit(&self, limit: Option<std::time::Duration>) {
        self.time_limit.set(limit);
    }

    /// Safe mode: UPDATE and DELETE without WHERE are refused, and DROP, ALTER TABLE and VACUUM
    /// need the person's confirmation first (`confirmation_token`). SQL can turn it on
    /// (`PRAGMA phai_safe = on`) but not off: only the program can.
    pub fn set_safe_mode(&self, on: bool) {
        self.safe.set(on);
        self.confirmed.set(false);
    }

    pub fn safe_mode(&self) -> bool {
        self.safe.get()
    }

    /// A new token for the person's program to show them. Given back by
    /// `PRAGMA phai_confirm = '<token>'`, it allows one DROP, ALTER TABLE or VACUUM in safe mode.
    /// Only this function makes one, so SQL alone (an AI's) can't confirm.
    pub fn confirmation_token(&self) -> Result<String> {
        let mut b = [0u8; 8];
        getrandom::getrandom(&mut b).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        let t: String = b.iter().map(|x| format!("{x:02x}")).collect();
        *self.confirm_token.borrow_mut() = Some(t.clone());
        self.confirmed.set(false);
        Ok(t)
    }

    /// The confirmation given, used up by the statement it allows.
    pub(crate) fn take_confirmation(&self) -> bool {
        self.confirmed.replace(false)
    }

    /// The audit log: each change on this connection adds a line to the table `_phai_audit`
    /// (time, `user`, statement, rows), in the same transaction as the change (None: off). With
    /// it on, statements can't write to `_phai_audit` themselves.
    pub fn set_audit(&self, user: Option<&str>) {
        *self.audit.borrow_mut() = user.map(str::to_string);
    }

    /// This connection's role (`Role::Owner` by default). Only the program sets it; SQL can't.
    pub fn set_role(&self, role: Role) {
        self.role.set(role);
    }

    pub fn role(&self) -> Role {
        self.role.get()
    }

    /// For an AI's or a guest's connection: only these tables and views may be read (None: all
    /// of them). The owner's connection isn't limited by it.
    pub fn set_readable_tables(&self, tables: Option<Vec<String>>) {
        *self.readable.borrow_mut() = tables;
    }

    pub(crate) fn readable_tables(&self) -> Option<Vec<String>> {
        if self.restricted() {
            self.readable.borrow().clone()
        } else {
            None
        }
    }

    /// *Share a copy*: the chosen tables, and of each only the chosen columns (None: all of
    /// them), written to a new file `dest` for an AI to read instead of this one. A private
    /// column (`_phai_columns`) goes into the copy masked, as an AI's connection would see it;
    /// the copy has no `_phai_columns`, `_phai_audit`, indexes, triggers or views. Encrypted with
    /// `key` when one is given, else plain. `dest` must not exist yet.
    #[cfg(any(windows, unix))]
    pub fn share_copy(&self, dest: impl AsRef<std::path::Path>, tables: &[(&str, Option<&[&str]>)], key: Option<&Key>) -> Result<()> {
        let dest = dest.as_ref();
        let labels = crate::sql::guard::Labels::load(self)?;
        let out = match key {
            Some(k) => Database::create_encrypted(dest, k)?,
            None => Database::create(dest)?,
        };
        let r = (|| -> Result<()> {
            out.execute("BEGIN", &[])?;
            for (name, cols) in tables {
                let t = self.cached_table(name).ok_or_else(|| Error::NoSuchTable(name.to_string()))?;
                if t.name.to_ascii_lowercase().starts_with("_phai_") {
                    return Err(Error::Sql(format!("{} is phai-sql's own table, not for sharing", t.name)));
                }
                let chosen: Vec<&crate::schema::Column> = match cols {
                    None => t.columns.iter().collect(),
                    Some(cs) => cs
                        .iter()
                        .map(|c| t.columns.iter().find(|x| x.name.eq_ignore_ascii_case(c)).ok_or_else(|| Error::Sql(format!("no such column: {}.{c}", t.name))))
                        .collect::<Result<_>>()?,
                };
                let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
                let defs: Vec<String> = chosen.iter().map(|c| {
                    let masked = labels.has(&t.name, &c.name);
                    // A masked value is text, whatever the column held.
                    let ty = if masked { "TEXT".to_string() } else { c.decl_type.clone() };
                    format!("{} {ty}", q(&c.name)).trim_end().to_string()
                }).collect();
                out.execute(&format!("CREATE TABLE {} ({})", q(&t.name), defs.join(", ")), &[])?;
                let list: Vec<String> = chosen.iter().map(|c| q(&c.name)).collect();
                let marks = vec!["?"; chosen.len()].join(", ");
                let ins = format!("INSERT INTO {} VALUES ({marks})", q(&t.name));
                let masks: Vec<Option<crate::sql::guard::Mask>> = chosen.iter().map(|c| labels.mask_of(&t.name, &c.name)).collect();
                let mut failed = None;
                self.query_unguarded_each(&format!("SELECT {} FROM {}", list.join(", "), q(&t.name)), &mut |row| {
                    let vals: Vec<Value> = row.iter().zip(&masks).map(|(v, m)| m.as_ref().map_or_else(|| v.clone(), |m| m.apply(v))).collect();
                    match out.execute(&ins, &vals) {
                        Ok(_) => true,
                        Err(e) => {
                            failed = Some(e);
                            false
                        }
                    }
                })?;
                if let Some(e) = failed {
                    return Err(e);
                }
            }
            out.execute("COMMIT", &[])?;
            Ok(())
        })();
        drop(out);
        if r.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        r
    }

    pub(crate) fn restricted(&self) -> bool {
        self.role.get() != Role::Owner
    }

    /// A query run for the engine itself (the labels of private columns), outside the role's
    /// checks and the limits.
    pub(crate) fn query_unguarded_each(&self, sql: &str, f: &mut dyn FnMut(&[Value]) -> bool) -> Result<()> {
        self.api_depth.set(self.api_depth.get() + 1);
        let r = self.query_each_inner(sql, &[], f);
        self.api_depth.set(self.api_depth.get() - 1);
        r.map(|_| ())
    }

    pub(crate) fn query_unguarded(&self, sql: &str) -> Result<QueryResult> {
        let mut rows = Vec::new();
        self.api_depth.set(self.api_depth.get() + 1);
        let r = self.query_each_inner(sql, &[], &mut |r| {
            rows.push(r.to_vec());
            true
        });
        self.api_depth.set(self.api_depth.get() - 1);
        Ok(QueryResult { columns: r?, rows })
    }

    /// Labelled columns of a table, for the role's checks on reading it whole.
    fn has_private_columns(&self, table: &str) -> Result<bool> {
        let labels = crate::sql::guard::Labels::load(self)?;
        let t = self.cached_table(table);
        Ok(t.is_some_and(|t| t.columns.iter().any(|c| labels.has(&t.name, &c.name))))
    }

    pub(crate) fn audit_user(&self) -> Option<String> {
        self.audit.borrow().clone()
    }

    /// A copy of the database as it is now, page by page, in one read (other connections go on
    /// reading and writing meanwhile; the copy is of one moment). The copy is a file in rollback
    /// mode, encrypted with the same key as this one when this one is encrypted, flushed before
    /// this returns. `dest` must not exist yet.
    #[cfg(any(windows, unix))]
    pub fn backup_to(&self, dest: impl AsRef<std::path::Path>) -> Result<()> {
        let dest = dest.as_ref();
        let out = crate::storage::FileStorage::create_new(dest)?;
        let r = (|| -> Result<()> {
            let _read = self.begin_read()?;
            let ps = self.pager.page_size();
            let n = self.pager.page_count();
            let lock = crate::file::pager::lock_page(ps);
            let mut at = 0u64;
            for p in 1..=n {
                if p == lock {
                    at += ps as u64;
                    continue;
                }
                let mut page = self.pager.page(p)?.to_vec();
                if p == 1 {
                    // Rollback mode (the WAL's frames are in the copy already); the size.
                    page[18] = 1;
                    page[19] = 1;
                    page[28..32].copy_from_slice(&n.to_be_bytes());
                }
                out.write_at(at, &self.pager.to_disk(p, &page)?)?;
                at += ps as u64;
            }
            out.set_len(u64::from(n) * ps as u64)?;
            out.sync()?;
            Ok(())
        })();
        drop(out);
        if r.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        r
    }

    /// Restores `src` into this open database: every page of `src` written over this one as one
    /// transaction (journaled, or into the WAL), as SQLite's `sqlite3_backup` does when its
    /// destination is open (the sqlite3 shell's `.restore`). Other connections, here or in other
    /// programs, see the old database or the restored one, never a mix; a crash leaves one or the
    /// other. As SQLite: page 1 comes from `src` with this file's schema cookie plus one, the WAL
    /// mark kept when this file is in WAL mode, the file cut to `src`'s size.
    ///
    /// Refused: this connection inside a transaction or with a statement running ("destination
    /// database is in use"), `src` writing (busy), `src` being this connection, a WAL file with
    /// another page size than `src`'s (SQLite's "attempt to write a readonly database"); and,
    /// where SQLite would go on but phai-sql can't do it exactly, another page size in rollback
    /// mode, another number of reserved bytes per page (one file encrypted, the other not), or
    /// another text encoding.
    pub fn restore_from(&self, src: &Database) -> Result<()> {
        if std::ptr::eq(self, src) {
            return Err(Error::Sql("source and destination must be distinct".into()));
        }
        if self.explicit.get() || self.readers.get() > 0 {
            return Err(Error::Sql("destination database is in use".into()));
        }
        if src.held.get() >= Lock::Reserved || src.pager.wal_writing() {
            return Err(Error::Busy("the source database is being written".into()));
        }
        if let Err(e) = self.begin_write() {
            self.unlock_if_idle();
            return Err(e);
        }
        let r = (|| -> Result<()> {
            let read = src.begin_read()?;
            let ps = self.pager.page_size();
            if src.pager.page_size() != ps {
                if self.pager.is_wal() {
                    return Err(Error::Sql("attempt to write a readonly database".into()));
                }
                return Err(Error::Unsupported(format!("restoring a database of {}-byte pages into one of {ps}-byte pages", src.pager.page_size())));
            }
            let old1 = self.pager.page(1)?.to_vec();
            let n = src.pager.page_count();
            let new1 = src.pager.page(1)?.to_vec();
            if n == 0 {
                return Err(Error::Unsupported("restoring an empty database".into()));
            }
            if new1[20] != old1[20] {
                return Err(Error::Unsupported("restoring a database with another number of reserved bytes per page (one encrypted, the other not)".into()));
            }
            // A file never written to yet has no encoding (0): it takes src's.
            if new1[56..60] != old1[56..60] && old1[56..60] != [0, 0, 0, 0] {
                return Err(Error::Unsupported("restoring a database in another text encoding".into()));
            }
            // The new size first: pages past it leave the cache (and, as VACUUM's shrink, are
            // kept by the journal), and pages past the old end may be put.
            self.pager.set_page_count(n);
            let lock = crate::file::pager::lock_page(ps);
            for p in 1..=n {
                if p == lock {
                    continue;
                }
                let mut page = if p == 1 { new1.clone() } else { src.pager.page(p)?.to_vec() };
                if p == 1 {
                    // backupOnePage: the size; sqlite3_backup_step: the schema cookie one past
                    // this file's, and the WAL mark (sqlite3BtreeSetVersion) when this file is
                    // in WAL mode.
                    page[28..32].copy_from_slice(&n.to_be_bytes());
                    let cookie = u32::from_be_bytes(old1[40..44].try_into().expect("4 bytes")).wrapping_add(1);
                    page[40..44].copy_from_slice(&cookie.to_be_bytes());
                    if self.pager.is_wal() {
                        page[18] = 2;
                        page[19] = 2;
                    }
                }
                self.pager.put(p, page);
            }
            drop(read);
            self.commit()
        })();
        match r {
            Ok(()) => self.reload_schema(),
            Err(e) => {
                let _ = self.rollback();
                Err(e)
            }
        }
    }

    /// Whether this database can be written, and if not, why.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    /// The tables, in the order sqlite_schema lists them (virtual ones included, marked
    /// unsupported).
    /// (These five read the schema again first if another program changed it.)
    pub fn tables(&self) -> Vec<Table> {
        self.refresh_quietly();
        self.cached_tables()
    }

    pub fn indexes(&self) -> Vec<Index> {
        self.refresh_quietly();
        self.cached_indexes()
    }

    pub fn views(&self) -> Vec<View> {
        self.refresh_quietly();
        self.cached_views()
    }

    /// A table by name, ignoring ASCII case as SQLite does.
    pub fn table(&self, name: &str) -> Option<Table> {
        self.refresh_quietly();
        self.cached_table(name)
    }

    pub fn index(&self, name: &str) -> Option<Index> {
        self.refresh_quietly();
        self.cached_index(name)
    }

    pub(crate) fn cached_tables(&self) -> Vec<Table> {
        self.schema.borrow().tables.iter().map(|t| (**t).clone()).collect()
    }

    pub(crate) fn cached_indexes(&self) -> Vec<Index> {
        self.schema.borrow().indexes.iter().map(|i| (**i).clone()).collect()
    }

    pub(crate) fn cached_views(&self) -> Vec<View> {
        let mut v = self.temp().map(|t| t.schema.borrow().views.clone()).unwrap_or_default();
        v.extend(self.schema.borrow().views.iter().cloned());
        v
    }

    pub(crate) fn cached_table(&self, name: &str) -> Option<Table> {
        self.table_rc(name).map(|t| (*t).clone())
    }

    /// A table without copying it: a TEMP one first, as SQLite looks.
    pub(crate) fn table_rc(&self, name: &str) -> Option<Rc<Table>> {
        if let Some(t) = self.temp().and_then(|d| d.schema.borrow().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned()) {
            return Some(t);
        }
        if let Some(t) = self.schema.borrow().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned() {
            return Some(t);
        }
        if self.has_attached() {
            return self.attached_table(name);
        }
        None
    }

    /// A table in the database of slot `k` (`aux.t`, `main.t`, `temp.t`).
    pub(crate) fn table_in(&self, k: u8, name: &str) -> Option<Rc<Table>> {
        match k {
            0 => self.schema.borrow().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned(),
            1 => self.temp().and_then(|d| d.schema.borrow().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned()),
            _ => self.schema_of(k)?.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned(),
        }
    }

    pub(crate) fn cached_index(&self, name: &str) -> Option<Index> {
        if let Some(i) = self.temp().and_then(|d| d.schema.borrow().indexes.iter().find(|i| i.name.eq_ignore_ascii_case(name)).map(|i| (**i).clone())) {
            return Some(i);
        }
        self.schema.borrow().indexes.iter().find(|i| i.name.eq_ignore_ascii_case(name)).map(|i| (**i).clone())
    }

    /// Every row of a table, in rowid order (primary key order for WITHOUT ROWID), read as they
    /// are needed. The file stays locked for reading (SHARED) until the Rows is dropped.
    pub fn rows(&self, table: &str) -> Result<Rows<'_>> {
        if self.restricted() && self.has_private_columns(table)? {
            return Err(Error::Sql(format!("this connection may not use private data that way: {table} has private columns; read it with a query, which masks them")));
        }
        let read = self.begin_read()?;
        let t = self.cached_table(table).ok_or_else(|| Error::NoSuchTable(table.into()))?;
        if let Some(why) = &t.unsupported {
            return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
        }
        let (usable, enc) = (self.header.borrow().usable_size() as usize, self.header.borrow().text_encoding);
        Ok(Rows { db: self, scan: Scan::new(&self.pager, usable, t.root, t.without_rowid), table: t, enc, _read: read })
    }

    /// Every entry of an index in key order, as stored: the indexed values, then the rowid (or
    /// the primary key for a WITHOUT ROWID table). No affinity is applied. The file stays locked
    /// for reading until it is dropped.
    pub fn index_entries(&self, index: &str) -> Result<IndexEntries<'_>> {
        if self.restricted() {
            if let Some(i) = self.cached_index(index) {
                if self.has_private_columns(&i.table)? {
                    return Err(Error::Sql(format!("this connection may not use private data that way: the index {index} is on a table with private columns")));
                }
            }
        }
        let read = self.begin_read()?;
        let i = self.cached_index(index).ok_or_else(|| Error::NoSuchTable(index.into()))?;
        if i.root == 0 {
            return Err(Error::Unsupported(format!("index {} has no pages", i.name)));
        }
        let (usable, enc) = (self.header.borrow().usable_size() as usize, self.header.borrow().text_encoding);
        Ok(IndexEntries { scan: Scan::new(&self.pager, usable, i.root, true), enc, _read: read })
    }

    // ------------------------------------------------------------ writing

    pub(crate) fn check_writable(&self) -> Result<()> {
        match &self.read_only {
            Some(why) => Err(Error::Unsupported(format!("this database can't be written: {why}"))),
            None => Ok(()),
        }
    }

    pub(crate) fn in_explicit(&self) -> bool {
        self.explicit.get()
    }

    pub(crate) fn set_explicit(&self, on: bool) {
        self.explicit.set(on);
    }

    /// Sets a 4-byte number in the header: inside the transaction open, or in one of its own.
    fn write_header_u32(&self, off: usize, v: u32) -> Result<()> {
        self.check_writable()?;
        if let Err(e) = self.begin_write() {
            self.unlock_if_idle();
            return Err(e);
        }
        if let Err(e) = self.pager.modify(1, |p| p[off..off + 4].copy_from_slice(&v.to_be_bytes())) {
            if !self.explicit.get() {
                let _ = self.rollback();
            }
            return Err(e);
        }
        if !self.explicit.get() {
            if let Err(e) = self.commit() {
                let _ = self.rollback();
                return Err(e);
            }
        }
        Ok(())
    }

    /// The transaction ended: no savepoints are left.
    pub(crate) fn end_savepoints(&self) {
        self.savepoints.borrow_mut().clear();
        self.savepoint_began.set(false);
    }

    /// Reads the schema again (after CREATE, DROP or ALTER).
    pub(crate) fn reload_schema(&self) -> Result<()> {
        let h = Header::parse(self.pager.page(1)?[..100].try_into().expect("100 bytes"))?;
        let mut s = load_schema(&self.pager, &h)?;
        self.stamp(&mut s);
        *self.header.borrow_mut() = h;
        *self.schema.borrow_mut() = Rc::new(s);
        self.memo.borrow_mut().clear();
        self.plans.borrow_mut().clear();
        *self.last_select.borrow_mut() = None;
        self.dml_plans.borrow_mut().clear();
        *self.last_dml.borrow_mut() = None;
        Ok(())
    }

    /// Adds one to the schema cookie, so other connections know the schema changed.
    pub(crate) fn bump_schema_cookie(&self) -> Result<()> {
        let mut p1 = self.pager.page(1)?.to_vec();
        let c = u32::from_be_bytes(p1[40..44].try_into().expect("4 bytes")).wrapping_add(1);
        p1[40..44].copy_from_slice(&c.to_be_bytes());
        self.pager.put(1, p1);
        Ok(())
    }

    /// Makes the transaction's changes permanent: originals into the journal and flushed, new
    /// pages into the file and flushed, the journal deleted.
    pub(crate) fn commit(&self) -> Result<()> {
        // The schema's changes are kept now (sqlite3CommitInternalChanges).
        self.schema_txn.set(false);
        // A statement's time limit doesn't stop its commit halfway.
        self.pager.set_deadline(None);
        // The TEMP tables' changes go with the transaction (in memory: nothing can half-fail).
        if let Some(t) = self.temp() {
            if t.pager.has_changes() {
                t.commit()?;
            }
        }
        // The attached file changed instead of main, if one was.
        if self.has_attached() {
            self.commit_attached()?;
        }
        if !self.pager.has_changes() {
            self.unlock_if_idle();
            return Ok(());
        }
        // An auto-vacuum file: packed (FULL mode), and its pointer map made right for the
        // pages as they now are (see file/autovac.rs).
        if let Some(u) = self.pager.auto_vacuum() {
            let incremental = self.pager.page(1)?[64..68] != [0, 0, 0, 0];
            let m = if incremental { crate::file::autovac::map(&self.pager, u)? } else { crate::file::autovac::pack(&self.pager, u, None)? };
            crate::file::autovac::write_ptrmap(&self.pager, u, &m)?;
        }
        let wal = self.pager.is_wal();
        if !wal {
            // Readers must be gone before the file changes under them: PENDING keeps new ones out
            // while those already reading finish. (In WAL mode readers go on: the file itself
            // doesn't change.)
            let start = Instant::now();
            let mut tries = 0;
            while !self.pager.storage().lock(Lock::Exclusive)? {
                if !wait_more(start, &mut tries, self.busy_ms.get()) {
                    return Err(Error::Busy("other programs are still reading the file".into()));
                }
            }
            self.held.set(Lock::Exclusive);
        }
        // The header: the change counter, the size, and the version that wrote it.
        let pc = self.pager.page_count();
        self.pager.modify(1, |p1| {
            let counter = u32::from_be_bytes(p1[24..28].try_into().expect("4 bytes")).wrapping_add(1);
            p1[24..28].copy_from_slice(&counter.to_be_bytes());
            p1[28..32].copy_from_slice(&pc.to_be_bytes());
            p1[92..96].copy_from_slice(&counter.to_be_bytes());
            p1[96..100].copy_from_slice(&WRITER_VERSION.to_be_bytes());
        })?;
        let ps = self.pager.page_size();
        let orig = self.pager.orig_count();
        let dirty = self.pager.dirty_pages();
        // A changed page past the file's end: only a damaged file gives one (a page number read
        // from it, past its page count). Written, it would grow the file to that page (fuzzing
        // found 1 TB asked for); refused before anything is written.
        if let Some((n, _)) = dirty.iter().find(|(n, _)| *n > self.pager.page_count()) {
            return Err(crate::error::corrupt(format!("page {n} is past the end of the file ({} pages)", self.pager.page_count())));
        }
        let db = self.pager.storage();
        // From here a failure may leave the file half written (its journal hot): read it all
        // again next time.
        self.stale.set(true);
        if wal {
            self.pager.wal_commit(&dirty)?;
            return self.committed(true);
        }
        let on_disk = matches!(self.jmode.get(), JournalMode::Delete | JournalMode::Truncate | JournalMode::Persist);
        let spilled = self.pager.take_journal();
        if let Some(jpath) = self.journal.as_ref().filter(|_| on_disk) {
            // Pages a spill already journaled are in the journal (and the file holds them as
            // they will be): only the others' originals go in.
            let fresh = |n: u32| !spilled.as_ref().is_some_and(|j| j.has(n));
            let mut need: Vec<u32> = dirty.iter().map(|(n, _)| *n).filter(|&n| n <= orig && fresh(n)).collect();
            // A file that shrinks (VACUUM): the pages cut off go into the journal too, or a power
            // cut after the cut couldn't put them back.
            let lock = crate::file::pager::lock_page(ps);
            need.extend((self.pager.page_count() + 1..=orig).filter(|&n| n != lock && fresh(n)));
            // Each original read straight into the journal's buffer, a chunk at a time.
            let mut original = |n: u32, buf: &mut [u8]| self.pager.original_page_into(n, buf);
            match spilled {
                Some(mut j) => j.append(&need, &mut original)?,
                None => {
                    let jf = retry_io(|| crate::storage::FileStorage::create_truncated(jpath))?;
                    journal::write(&jf, ps, orig, &need, &mut original)?;
                    drop(jf);
                }
            }
        }
        // No journal on disk (journal_mode MEMORY or OFF, or a storage with no file beside it): the
        // originals are kept in memory, so a write that fails part way (a full disk, a storage
        // that refuses) is put back before the error is given, as SQLite's in-memory journal
        // does, and the file stays as it was. A crash, as in SQLite, can still leave it damaged.
        let undo = if on_disk && self.journal.is_some() {
            None
        } else {
            let mut pages = Vec::new();
            for (n, _) in dirty.iter().filter(|(n, _)| *n <= orig) {
                let mut buf = vec![0u8; ps];
                self.pager.original_page_into(*n, &mut buf)?;
                pages.push((*n, buf));
            }
            Some((pages, db.len()?))
        };
        let written = (|| -> Result<()> {
            if self.pager.codec().is_some() {
                for (n, data) in &dirty {
                    db.write_at(u64::from(n - 1) * ps as u64, &self.pager.to_disk(*n, data)?)?;
                }
            } else {
                crate::file::pager::write_runs(db, ps, &dirty)?;
            }
            let want = u64::from(self.pager.page_count()) * ps as u64;
            if db.len()? != want {
                db.set_len(want)?;
            }
            db.sync()?;
            Ok(())
        })();
        if let Err(e) = written {
            if let Some((pages, len)) = undo {
                // Best effort: the error that stopped the commit is the one given.
                for (n, buf) in &pages {
                    let _ = db.write_at(u64::from(n - 1) * ps as u64, buf);
                }
                let _ = db.set_len(len);
                let _ = db.sync();
            }
            return Err(e);
        }
        if let Some(jpath) = self.journal.as_ref().filter(|_| on_disk) {
            crate::testing::before_other()?;
            // The moment the transaction counts as done: the journal no longer hot.
            self.finish_journal(jpath)?;
        }
        self.committed(false)
    }

    /// The journal no longer hot, as the journal mode leaves it: deleted, emptied, or its header
    /// zeroed.
    fn finish_journal(&self, jpath: &Path) -> Result<()> {
        match self.jmode.get() {
            JournalMode::Truncate => {
                let jf = retry_io(|| crate::storage::FileStorage::open_read_write(jpath))?;
                jf.set_len(0)?;
                jf.sync()?;
            }
            JournalMode::Persist => {
                let jf = retry_io(|| crate::storage::FileStorage::open_read_write(jpath))?;
                jf.write_at(0, &[0u8; 28])?;
                jf.sync()?;
            }
            _ => remove_journal(jpath)?,
        }
        Ok(())
    }

    fn committed(&self, wal: bool) -> Result<()> {
        self.pager.committed();
        let p1 = self.pager.page(1)?;
        self.seen.set(p1[24..44].try_into().expect("20 bytes"));
        self.stale.set(false);
        *self.header.borrow_mut() = Header::parse(p1[..100].try_into().expect("100 bytes"))?;
        self.unlock_if_idle();
        // In WAL mode, once the WAL holds enough frames, they are copied into the file (as
        // SQLite's wal_autocheckpoint, 1,000 frames by default). It only helps: an error here
        // leaves the frames where they are, committed.
        let auto = self.autocheckpoint.get();
        if wal && auto > 0 && !self.explicit.get() && self.readers.get() == 0 && self.pager.wal_frames() >= auto {
            let _ = self.pager.wal_checkpoint(CheckpointMode::Passive, &mut || false);
        }
        Ok(())
    }

    /// In WAL mode, copies what it can of the WAL into the database file, waiting for nobody
    /// (SQLite's `PRAGMA wal_checkpoint(PASSIVE)`). Gives the frames in the WAL and how many of
    /// them are now in the file; (0, 0) for a file not in WAL mode.
    pub fn checkpoint(&self) -> Result<(u32, u32)> {
        let (_, log, done) = self.checkpoint_with(CheckpointMode::Passive)?;
        Ok((log, done))
    }

    /// A checkpoint in one of SQLite's modes; FULL, RESTART and TRUNCATE wait up to the busy
    /// timeout for the writer and the readers they need gone. Gives whether it gave up waiting,
    /// the frames in the WAL and how many are in the file ((0, 0) after TRUNCATE, and outside
    /// WAL mode).
    pub fn checkpoint_with(&self, mode: CheckpointMode) -> Result<(bool, u32, u32)> {
        self.check_writable()?;
        if self.explicit.get() || self.readers.get() > 0 {
            return Err(Error::Sql("cannot checkpoint while a transaction or a read is in progress".into()));
        }
        let start = Instant::now();
        let mut tries = 0;
        let ms = self.busy_ms.get();
        Ok(self.pager.wal_checkpoint(mode, &mut || wait_more(start, &mut tries, ms))?.unwrap_or((false, 0, 0)))
    }

    /// In WAL mode, a checkpoint after a commit leaves the WAL with at least this many frames
    /// (SQLite's `wal_autocheckpoint`, 1,000 by default; 0: never).
    pub fn set_wal_autocheckpoint(&self, frames: u32) {
        self.autocheckpoint.set(frames);
    }

    /// Drops the transaction's changes and, outside BEGIN ... COMMIT, its locks.
    pub(crate) fn rollback(&self) -> Result<()> {
        if let Some(t) = self.temp() {
            if t.pager.has_changes() {
                t.rollback()?;
            }
        }
        if self.has_attached() {
            self.rollback_attached()?;
        }
        // Pages spilled into the file: the journal puts every original back, as a hot journal's
        // playback would, and the file is cut to its old size.
        let mut undone = Ok(());
        if let Some(j) = self.pager.take_journal() {
            undone = journal::play_back(j.storage(), self.pager.storage(), false).map(|_| ());
            drop(j);
            if undone.is_ok() {
                if let Some(jpath) = &self.journal {
                    undone = self.finish_journal(jpath);
                }
            }
            if undone.is_err() {
                // The journal stays hot: the next read plays it back.
                self.stale.set(true);
            }
        }
        self.pager.rolled_back();
        // A transaction that changed the schema: SQLite reads it again (sqlite3RollbackAll).
        if self.schema_txn.replace(false) {
            *self.tbl_hash.borrow_mut() = None;
            self.stat1_stale.set(false);
        }
        self.fk_deferred.set(0);
        self.fk_statement.set(0);
        self.end_savepoints();
        // After a commit that failed halfway, the file is read again on the next read instead.
        let r = if self.stale.get() { Ok(()) } else { self.reload_schema() };
        self.unlock_if_idle();
        undone.and(r)
    }
}

/// An empty database file of one page: the header and an empty sqlite_schema, marked as Phai's.
fn empty_file(page_size: usize, reserved: u8) -> Vec<u8> {
    let mut b = vec![0u8; page_size];
    b[..16].copy_from_slice(MAGIC);
    let ps = if page_size == 65536 { 1u16 } else { page_size as u16 };
    b[16..18].copy_from_slice(&ps.to_be_bytes());
    b[18] = 1; // rollback journal
    b[19] = 1;
    b[20] = reserved; // bytes kept at the end of each page (80 for an encrypted file)
    b[21] = 64;
    b[22] = 32;
    b[23] = 32;
    b[24..28].copy_from_slice(&1u32.to_be_bytes()); // change counter
    b[28..32].copy_from_slice(&1u32.to_be_bytes()); // pages
    b[44..48].copy_from_slice(&4u32.to_be_bytes()); // schema format
    b[56..60].copy_from_slice(&1u32.to_be_bytes()); // UTF-8
    b[68..72].copy_from_slice(&PHAI_APPLICATION_ID.to_be_bytes());
    b[92..96].copy_from_slice(&1u32.to_be_bytes()); // version-valid-for
    b[96..100].copy_from_slice(&WRITER_VERSION.to_be_bytes());
    // sqlite_schema: an empty table leaf at offset 100.
    b[100] = 13;
    let start = if page_size == 65536 { 0 } else { page_size as u16 };
    b[105..107].copy_from_slice(&start.to_be_bytes());
    b
}

fn load_schema(pager: &Pager, header: &Header) -> Result<Schema> {
    let mut s = Schema::default();
    for entry in Scan::new(pager, header.usable_size() as usize, 1, false) {
        let entry = entry?;
        let v = record::decode(&entry.payload, header.text_encoding)?;
        let text = |i: usize| match v.get(i) {
            Some(Value::Text(s)) => Some(s.clone()),
            _ => None,
        };
        let (Some(kind), Some(name)) = (text(0), text(1)) else {
            return Err(corrupt("a row of sqlite_schema has no type or name"));
        };
        let tbl_name = text(2).unwrap_or_default();
        let root = match v.get(3) {
            Some(Value::Integer(r)) => u32::try_from(*r).map_err(|_| corrupt(format!("{name} has root page {r}")))?,
            _ => 0,
        };
        let sql = text(4);
        match kind.as_str() {
            "table" => s.tables.push(Rc::new(schema::table(name, root, sql.unwrap_or_default()))),
            "index" => {
                let (columns, partial) = sql.as_deref().map(schema::parse_index).unwrap_or((None, false));
                s.indexes.push(Rc::new(Index { name, table: tbl_name, root, sql, columns, partial }))
            }
            "view" => s.views.push(View { name, sql: sql.unwrap_or_default() }),
            "trigger" => s.triggers.push((name, tbl_name, sql.unwrap_or_default())),
            _ => {}
        }
    }
    Ok(s)
}

impl Drop for Database {
    /// The last connection to a WAL file copies the WAL into it and deletes the -wal, as SQLite's
    /// does. It knows it is the last when it can lock the file EXCLUSIVE: every other connection
    /// in WAL mode holds SHARED while it is open.
    fn drop(&mut self) {
        if crate::testing::has_crashed() || !self.pager.is_wal() || self.read_only.is_some() {
            return;
        }
        self.explicit.set(false);
        self.pager.wal_end_write();
        self.pager.wal_end_read();
        if self.pager.storage().lock(Lock::Exclusive).unwrap_or(false) {
            let _ = self.pager.wal_close();
        }
    }
}

impl Database {
    // ------------------------------------------------------------ pragmas

    /// The pragmas phai-sql knows: journal_mode, wal_checkpoint, wal_autocheckpoint,
    /// busy_timeout and locking_mode, each read (no value) or set, answering as SQLite does.
    /// `PRAGMA schema.name`: main's, the temporary database's, or an attached file's, asked of
    /// that database itself and given its name where it would say "main". An attached file's are
    /// the ones that read it; one that sets something there is a later stage (docs/attach.md).
    /// Without a schema, `integrity_check` and `quick_check` check every database, as SQLite's do.
    pub(crate) fn pragma_in(&self, schema: Option<&str>, name: &str, value: Option<&str>) -> Result<QueryResult> {
        let Some(s) = schema else {
            let r = self.pragma(name, value)?;
            if matches!(name, "integrity_check" | "quick_check") && self.has_attached() {
                return self.check_every_database(r, name, value);
            }
            return Ok(r);
        };
        let k = self.slot_named(s).ok_or_else(|| Error::Sql(format!("unknown database {s}")))?;
        let shown = self.slot_name(k).unwrap_or_else(|| s.to_string());
        if name == "table_list" {
            // That database's rows of the whole list.
            let mut r = self.pragma(name, value)?;
            r.rows.retain(|row| matches!(row.first(), Some(Value::Text(x)) if *x == shown));
            return Ok(r);
        }
        if k == 0 {
            return self.pragma(name, value);
        }
        const READS: [&str; 15] = ["table_info", "table_xinfo", "index_list", "index_info", "index_xinfo", "foreign_key_list", "integrity_check", "quick_check", "page_count", "page_size", "user_version", "application_id", "schema_version", "freelist_count", "journal_mode"];
        let reads = READS.contains(&name) && (value.is_none() || matches!(name, "table_info" | "table_xinfo" | "index_list" | "index_info" | "index_xinfo" | "foreign_key_list" | "integrity_check" | "quick_check"));
        if !reads {
            return Err(Error::Unsupported(format!("PRAGMA {s}.{name}{} (a later stage: docs/attach.md)", value.map_or(String::new(), |v| format!(" = {v}")))));
        }
        let mut r = if k == 1 {
            self.temp_db().pragma(name, value)?
        } else {
            let a = self.attached_at(k).ok_or_else(|| Error::Sql(format!("unknown database {s}")))?;
            self.read_attached(&a)?;
            a.pragma(name, value)?
        };
        rename_main(&mut r, name, &shown);
        Ok(r)
    }

    /// integrity_check or quick_check of main (`r`), then of each attached file: their problems
    /// together, "ok" when there are none, at most the limit given in all.
    fn check_every_database(&self, r: QueryResult, name: &str, value: Option<&str>) -> Result<QueryResult> {
        let limit = value.and_then(|v| v.trim().parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(100);
        let ok = |row: &Vec<Value>| matches!(row.first(), Some(Value::Text(t)) if t == "ok");
        let mut rows: Vec<Vec<Value>> = r.rows.into_iter().filter(|row| !ok(row)).collect();
        for (k, a) in (2u8..).zip(self.attached_dbs()) {
            if rows.len() >= limit {
                break;
            }
            self.read_attached(&a)?;
            let mut ar = a.pragma(name, value)?;
            rename_main(&mut ar, name, &self.slot_name(k).unwrap_or_default());
            rows.extend(ar.rows.into_iter().filter(|row| !ok(row)));
        }
        rows.truncate(limit);
        if rows.is_empty() {
            rows.push(vec![Value::Text("ok".into())]);
        }
        Ok(QueryResult { columns: r.columns, rows })
    }

    pub(crate) fn pragma(&self, name: &str, value: Option<&str>) -> Result<QueryResult> {
        let one = |col: &str, v: Value| QueryResult { columns: vec![col.to_string()], rows: vec![vec![v]] };
        // An AI's or a guest's connection reads: a pragma that sets something is refused, except
        // turning safe mode on (the pragmas that take a table's name only read).
        if self.restricted() && value.is_some() && !matches!(name, "table_info" | "table_xinfo" | "index_list" | "index_info" | "index_xinfo" | "foreign_key_list" | "foreign_key_check" | "integrity_check" | "quick_check") && !(name == "phai_safe" && matches!(value, Some("on" | "1" | "true" | "yes"))) {
            return Err(Error::Sql(format!("this connection only reads: PRAGMA {name} = ... is refused")));
        }
        let value = value.map(str::to_ascii_lowercase);
        let number = |v: &str| v.parse::<i64>().map_err(|_| Error::Sql(format!("{name}: {v} is not a number")));
        match name {
            "journal_mode" => {
                if let Some(v) = value.as_deref() {
                    if self.path.is_some() {
                        let mode = match v {
                            "delete" => Some(JournalMode::Delete),
                            "truncate" => Some(JournalMode::Truncate),
                            "persist" => Some(JournalMode::Persist),
                            "memory" => Some(JournalMode::Memory),
                            "off" => Some(JournalMode::Off),
                            _ => None,
                        };
                        match (v, mode) {
                            // Inside a transaction the mode stays, and the pragma says the one in
                            // use (as SQLite does once the transaction has written).
                            ("wal", _) | (_, Some(_)) if self.explicit.get() => {}
                            ("wal", _) => self.to_wal()?,
                            (_, Some(m)) => {
                                self.to_rollback()?;
                                let was = self.jmode.replace(m);
                                // Leaving PERSIST or TRUNCATE for a mode that keeps none: the journal
                                // left beside the file goes, as SQLite deletes it.
                                let keeps = |m: JournalMode| matches!(m, JournalMode::Truncate | JournalMode::Persist);
                                if keeps(was) && !keeps(m) {
                                    if let Some(j) = &self.journal {
                                        remove_journal(j)?;
                                    }
                                }
                            }
                            // SQLite ignores a mode it doesn't know and says the one in use.
                            _ => {}
                        }
                    }
                }
                Ok(one("journal_mode", Value::Text(self.journal_mode().into())))
            }
            "wal_checkpoint" => {
                // SQLite takes a mode it doesn't know as PASSIVE.
                let mode = match value.as_deref() {
                    Some("full") => CheckpointMode::Full,
                    Some("restart") => CheckpointMode::Restart,
                    Some("truncate") => CheckpointMode::Truncate,
                    _ => CheckpointMode::Passive,
                };
                let (busy, log, done) = if self.pager.is_wal() {
                    let (b, f, d) = self.checkpoint_with(mode)?;
                    (i64::from(b), i64::from(f), i64::from(d))
                } else {
                    (0, -1, -1)
                };
                Ok(QueryResult { columns: vec!["busy".into(), "log".into(), "checkpointed".into()], rows: vec![vec![Value::Integer(busy), Value::Integer(log), Value::Integer(done)]] })
            }
            "wal_autocheckpoint" => {
                if let Some(v) = value.as_deref() {
                    self.autocheckpoint.set(number(v)?.clamp(0, i64::from(u32::MAX)) as u32);
                }
                Ok(one("wal_autocheckpoint", Value::Integer(i64::from(self.autocheckpoint.get()))))
            }
            // PRAGMA analysis_limit [= N]: N read as sqlite3DecOrHexToI64 reads it, kept when
            // not negative.
            "analysis_limit" => {
                if let Some(v) = value.as_deref() {
                    let v = v.trim();
                    let n = match v.strip_prefix("0x") {
                        Some(h) => u64::from_str_radix(h, 16).ok().map(|x| x as i64),
                        None => v.parse::<i64>().ok(),
                    };
                    if let Some(n) = n.filter(|n| *n >= 0) {
                        self.analysis_limit.set((n & 0x7fff_ffff) as i32);
                    }
                }
                Ok(one("analysis_limit", Value::Integer(i64::from(self.analysis_limit.get()))))
            }
            "optimize" => crate::sql::dml::optimize_pragma(self, value.as_deref()),
            "cache_size" => {
                if let Some(v) = value.as_deref() {
                    // SQLite reads the number as atoi does: its leading digits, else 0.
                    let t = v.trim();
                    let digits = t.char_indices().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+'))).count();
                    let n = t[..digits].parse::<i64>().unwrap_or(0).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
                    self.cache_size.set(n);
                    let ps = self.pager.page_size() as i64;
                    let pages = if n >= 0 { n } else { n.saturating_neg().saturating_mul(1024) / ps };
                    self.pager.set_cache_pages(pages.clamp(0, 1 << 30) as usize);
                    return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() });
                }
                Ok(one("cache_size", Value::Integer(self.cache_size.get())))
            }
            "phai_safe" => {
                if let Some(v) = value.as_deref() {
                    match v {
                        "1" | "on" | "true" | "yes" => self.safe.set(true),
                        "0" | "off" | "false" | "no" if self.safe.get() => {
                            return Err(Error::Sql("safe mode is turned off by the program (Database::set_safe_mode), not by SQL".into()));
                        }
                        _ => {}
                    }
                    return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() });
                }
                Ok(one("phai_safe", Value::Integer(self.safe.get() as i64)))
            }
            "phai_confirm" => {
                // The token as written (the value above is lower-cased; tokens are lower-case hex).
                let given = value.as_deref().map(|v| v.trim_matches('\'').trim_matches('"').to_string());
                let kept = self.confirm_token.borrow_mut().take();
                match (given, kept) {
                    (Some(g), Some(k)) if g == k => {
                        self.confirmed.set(true);
                        Ok(QueryResult { columns: Vec::new(), rows: Vec::new() })
                    }
                    _ => Err(Error::Sql("phai_confirm: not the token the person's program gave (each token works once)".into())),
                }
            }
            "busy_timeout" => {
                if let Some(v) = value.as_deref() {
                    self.busy_ms.set(number(v)?.max(0) as u64);
                }
                Ok(one("timeout", Value::Integer(self.busy_ms.get() as i64)))
            }
            // Pragmas programs written for SQLite set as they open a file (Phai Browser's storage does):
            // taken, so the program goes on, and answered with what phai-sql really does.
            // synchronous: every commit is synced to the disk (FULL, 2), whatever is asked; a lower
            // level would only risk the last commits on a power cut.
            "synchronous" => {
                if let Some(v) = value.as_deref() {
                    let v = v.trim_matches(|c| c == '\'' || c == '"');
                    let ok = ["off", "normal", "full", "extra", "0", "1", "2", "3"].iter().any(|k| v.eq_ignore_ascii_case(k));
                    if !ok {
                        return Err(Error::Sql(format!("unknown synchronous level: {v}")));
                    }
                }
                Ok(one("synchronous", Value::Integer(2)))
            }
            // mmap_size: phai-sql reads through its own page cache and never maps the file, so 0.
            "mmap_size" => {
                if let Some(v) = value.as_deref() {
                    number(v)?;
                }
                Ok(one("mmap_size", Value::Integer(0)))
            }
            "journal_size_limit" => {
                if let Some(v) = value.as_deref() {
                    self.journal_size_limit.set(number(v)?.max(-1));
                }
                Ok(one("journal_size_limit", Value::Integer(self.journal_size_limit.get())))
            }
            "locking_mode" => {
                match value.as_deref() {
                    Some("exclusive") => self.set_exclusive_locking(true),
                    Some("normal") => self.set_exclusive_locking(false),
                    _ => {}
                }
                Ok(one("locking_mode", Value::Text(if self.keep_locks.get() { "exclusive" } else { "normal" }.into())))
            }
            // The header's numbers for programs: read, or set in a write of their own (or in the
            // transaction open). SQLite keeps them as signed 32-bit numbers.
            "user_version" | "application_id" => {
                let off = if name == "user_version" { 60 } else { 68 };
                if let Some(v) = value.as_deref() {
                    let n = atoi32(v) as u32;
                    self.write_header_u32(off, n)?;
                    return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() });
                }
                let h = self.header();
                let n = if off == 60 { h.user_version } else { h.application_id };
                Ok(one(name, Value::Integer(i64::from(n as i32))))
            }
            "page_count" | "freelist_count" | "page_size" | "schema_version" => {
                let _read = self.begin_read()?;
                let h = self.header.borrow().clone();
                let n = match name {
                    "page_count" => i64::from(self.pager.page_count()),
                    "freelist_count" => i64::from(h.freelist_count),
                    "page_size" => i64::from(h.page_size),
                    _ => i64::from(h.schema_cookie as i32),
                };
                if value.is_some() && name != "page_size" {
                    return Err(Error::Unsupported(format!("setting PRAGMA {name}")));
                }
                // PRAGMA page_size = n changes nothing in a file that has pages (as in SQLite),
                // and gives no row.
                if value.is_some() {
                    return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() });
                }
                Ok(one(name, Value::Integer(n)))
            }
            // 0 none, 1 FULL, 2 INCREMENTAL. Set only while the file has no table yet (SQLite
            // changes a file with tables only through VACUUM, which phai-sql doesn't do for these).
            "auto_vacuum" => {
                if let Some(v) = value.as_deref() {
                    let want = match v {
                        "0" | "none" => 0u32,
                        "1" | "full" => 1,
                        "2" | "incremental" => 2,
                        _ => return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() }),
                    };
                    let empty = { let _read = self.begin_read()?; self.schema().tables.is_empty() && self.pager.page_count() <= 1 };
                    if empty {
                        self.write_header_u32(52, u32::from(want != 0))?;
                        self.write_header_u32(64, u32::from(want == 2))?;
                        let usable = self.header().usable_size() as usize;
                        self.pager.set_auto_vacuum(if want != 0 { usable } else { 0 });
                    }
                    return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() });
                }
                let h = self.header();
                Ok(one("auto_vacuum", Value::Integer(if h.largest_root == 0 { 0 } else if h.incremental_vacuum { 2 } else { 1 })))
            }
            "incremental_vacuum" => {
                let Some(u) = self.pager.auto_vacuum() else { return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() }) };
                let n = value.as_deref().map(number).transpose()?.unwrap_or(0);
                self.check_writable()?;
                if let Err(e) = self.begin_write() {
                    self.unlock_if_idle();
                    return Err(e);
                }
                let r = crate::file::autovac::pack(&self.pager, u, if n > 0 { Some(n as usize) } else { None }).map(|_| ());
                if r.is_err() || !self.explicit.get() {
                    if let Err(e) = r.and_then(|()| self.commit()) {
                        let _ = self.rollback();
                        return Err(e);
                    }
                }
                Ok(QueryResult { columns: Vec::new(), rows: Vec::new() })
            }
            "foreign_keys" => {
                // As in SQLite: changed only outside a transaction (inside one it does nothing).
                if let Some(v) = value.as_deref() {
                    if !self.explicit.get() {
                        self.fk_on.set(pragma_boolean(v));
                    }
                    return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() });
                }
                Ok(one("foreign_keys", Value::Integer(self.fk_on.get() as i64)))
            }
            "table_info" | "table_xinfo" | "index_list" | "index_info" | "index_xinfo" => {
                let _read = self.begin_read()?;
                let Some(arg) = value.as_deref() else { return Ok(QueryResult { columns: Vec::new(), rows: Vec::new() }) };
                // The argument as written (lower-cased above): names are found ignoring case.
                match name {
                    "table_info" => crate::sql::pragma::table_info(self, arg, false),
                    "table_xinfo" => crate::sql::pragma::table_info(self, arg, true),
                    "index_list" => crate::sql::pragma::index_list(self, arg),
                    "index_info" => crate::sql::pragma::index_info(self, arg, false),
                    _ => crate::sql::pragma::index_info(self, arg, true),
                }
            }
            "table_list" => {
                let _read = self.begin_read()?;
                crate::sql::pragma::table_list(self)
            }
            "database_list" => {
                // main, temp once it exists, then the attached ones, each with its slot.
                let file = self.path.as_ref().map_or(String::new(), |p| p.display().to_string());
                let mut rows = vec![vec![Value::Integer(0), Value::Text("main".into()), Value::Text(file)]];
                if self.temp().is_some() {
                    rows.push(vec![Value::Integer(1), Value::Text("temp".into()), Value::Text(String::new())]);
                }
                for (i, (name, file)) in self.attached_names().into_iter().enumerate() {
                    rows.push(vec![Value::Integer(i as i64 + 2), Value::Text(name), Value::Text(file)]);
                }
                Ok(QueryResult { columns: vec!["seq".into(), "name".into(), "file".into()], rows })
            }
            "encoding" => {
                let e = match self.header().text_encoding {
                    crate::file::header::TextEncoding::Utf8 => "UTF-8",
                    crate::file::header::TextEncoding::Utf16Le => "UTF-16le",
                    crate::file::header::TextEncoding::Utf16Be => "UTF-16be",
                };
                Ok(one("encoding", Value::Text(e.into())))
            }
            "foreign_key_list" => {
                let t = value.as_deref().ok_or_else(|| Error::Sql("foreign_key_list needs a table".into()))?;
                crate::sql::fkey::list(self, t)
            }
            "integrity_check" | "quick_check" => crate::sql::integrity::check(self, value.as_deref(), name == "quick_check"),
            "foreign_key_check" => {
                let _read = self.begin_read()?;
                crate::sql::fkey::check(self, value.as_deref())
            }
            _ => Err(Error::Unsupported(format!("PRAGMA {name} (a later stage)"))),
        }
    }

    /// "wal", the rollback journal's mode ("delete", "truncate", "persist", "memory", "off"), or
    /// "memory" for a database that isn't a file.
    pub fn journal_mode(&self) -> &'static str {
        if self.path.is_none() {
            "memory"
        } else if self.pager.is_wal() {
            "wal"
        } else {
            match self.jmode.get() {
                JournalMode::Delete => "delete",
                JournalMode::Truncate => "truncate",
                JournalMode::Persist => "persist",
                JournalMode::Memory => "memory",
                JournalMode::Off => "off",
            }
        }
    }

    fn can_switch(&self, to: &str) -> Result<()> {
        self.check_writable()?;
        if self.explicit.get() {
            return Err(Error::Sql(format!("cannot change into {to} mode from within a transaction")));
        }
        if self.readers.get() > 0 {
            return Err(Error::Sql(format!("cannot change into {to} mode while a read is in progress")));
        }
        Ok(())
    }

    /// Into WAL mode: the header's read and write versions become 2 in an ordinary (journaled)
    /// commit, then the file is read through a WAL from the next read on.
    fn to_wal(&self) -> Result<()> {
        if self.pager.is_wal() {
            return Ok(());
        }
        self.can_switch("wal")?;
        self.begin_write()?;
        let r = self.pager.modify(1, |p| {
            p[18] = 2;
            p[19] = 2;
        });
        if let Err(e) = r.and_then(|()| self.commit()) {
            let _ = self.rollback();
            return Err(e);
        }
        let path = self.path.as_deref().expect("a file");
        self.pager.set_wal(crate::file::wal::Wal::open(path, self.pager.page_size())?);
        self.stale.set(true);
        drop(self.begin_read()?);
        Ok(())
    }

    /// Back to a rollback journal. As SQLite does it, only with the file to itself (every other
    /// connection in WAL mode holds SHARED, so EXCLUSIVE means none is left): the WAL is copied
    /// into the file and deleted, then the header's versions become 1 in a journaled commit.
    fn to_rollback(&self) -> Result<()> {
        if !self.pager.is_wal() {
            return Ok(());
        }
        self.can_switch("delete")?;
        let s = self.pager.storage();
        let start = Instant::now();
        let mut tries = 0;
        while !s.lock(Lock::Exclusive)? {
            if !wait_more(start, &mut tries, self.busy_ms.get()) {
                s.unlock(Lock::Shared)?;
                return Err(Error::Busy("other programs have the file open in WAL mode".into()));
            }
        }
        self.held.set(Lock::Exclusive);
        self.pager.wal_end_write();
        self.pager.wal_end_read();
        let r = (|| -> Result<()> {
            if !self.pager.wal_close()? {
                return Err(Error::Busy("the WAL could not all be copied into the file".into()));
            }
            self.pager.drop_wal();
            if let Some(p) = &self.path {
                let _ = std::fs::remove_file(side(p, "-shm"));
            }
            // Another program may have committed since this connection last read: its frames
            // are in the file now. The header, the page count and the cached pages come from the
            // file as it is before page 1 is changed, or the commit below would write an old page
            // 1 and cut the file to an old size (SQLite reads again under the lock:
            // sqlite3PagerSetJournalMode, sqlite3PagerSharedLock).
            let h = self.file_header()?;
            let now: [u8; 20] = h[24..44].try_into().expect("20 bytes");
            let header = Header::parse(&h)?;
            let on_disk = (s.len()? / self.pager.page_size() as u64) as u32;
            self.pager.reset(if header.page_count_valid() { header.page_count } else { on_disk });
            self.apply_header(header)?;
            self.seen.set(now);
            self.pager.modify(1, |p| {
                p[18] = 1;
                p[19] = 1;
            })?;
            self.commit()
        })();
        if let Err(e) = r {
            let _ = self.rollback();
            if self.pager.is_wal() {
                let _ = s.unlock(Lock::Shared);
                self.held.set(Lock::Shared);
            }
            return Err(e);
        }
        Ok(())
    }
}

/// A query of the engine's own inside a statement in progress (`Database::inside`): until it is
/// dropped, no lock is lowered and no WAL write ended. Dropped on every way out, an error too.
pub(crate) struct Inside<'a> {
    db: &'a Database,
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.db.inside.set(self.db.inside.get() - 1);
    }
}

impl Database {
    /// Starts a query of the engine's own inside the statement in progress (see `Inside`).
    pub(crate) fn inside(&self) -> Inside<'_> {
        self.inside.set(self.inside.get() + 1);
        Inside { db: self }
    }
}

/// A read in progress: while any is, the connection keeps SHARED.
pub(crate) struct ReadGuard<'a> {
    db: &'a Database,
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        self.db.readers.set(self.db.readers.get() - 1);
        self.db.unlock_if_idle();
    }
}

/// The rows of one table.
pub struct Rows<'a> {
    db: &'a Database,
    scan: Scan<'a>,
    table: Table,
    enc: TextEncoding,
    _read: ReadGuard<'a>,
}

impl Iterator for Rows<'_> {
    type Item = Result<Row>;

    fn next(&mut self) -> Option<Result<Row>> {
        let entry = match self.scan.next()? {
            Ok(e) => e,
            Err(e) => return Some(Err(e)),
        };
        // VIRTUAL generated columns are worked out from the row, as a SELECT gives them.
        Some(record::decode(&entry.payload, self.enc).and_then(|stored| assemble(&self.table, entry.rowid, stored)).and_then(|mut row| {
            crate::sql::dml::generated_values(self.db, &self.table, &mut row.values, true)?;
            Ok(row)
        }))
    }
}

/// A stored record turned into the table's columns: values put back in column order, columns
/// added later read as their DEFAULT, the rowid alias filled in, REAL columns stored as integers
/// read as reals (as SQLite does).
pub(crate) fn assemble(t: &Table, rowid: i64, mut stored: Vec<Value>) -> Result<Row> {
    let mut values = vec![Value::Null; t.columns.len()];
    for (pos, &col) in t.storage.iter().enumerate() {
        values[col] = if pos < stored.len() {
            std::mem::replace(&mut stored[pos], Value::Null)
        } else {
            let c = &t.columns[col];
            if c.default_unreadable {
                return Err(Error::Unsupported(format!("column {} of {} has a DEFAULT this stage can't compute, and an older row needs it", c.name, t.name)));
            }
            c.default.clone().unwrap_or(Value::Null)
        };
    }
    if let Some(a) = t.rowid_alias {
        if values[a] == Value::Null {
            values[a] = Value::Integer(rowid);
        }
    }
    for (v, c) in values.iter_mut().zip(&t.columns) {
        if let (Affinity::Real, Value::Integer(i)) = (c.affinity, &*v) {
            *v = Value::Real(*i as f64);
        }
    }
    Ok(Row { rowid: (!t.without_rowid).then_some(rowid), values })
}

/// The entries of one index.
pub struct IndexEntries<'a> {
    scan: Scan<'a>,
    enc: TextEncoding,
    _read: ReadGuard<'a>,
}

impl Iterator for IndexEntries<'_> {
    type Item = Result<Vec<Value>>;

    fn next(&mut self) -> Option<Result<Vec<Value>>> {
        Some(self.scan.next()?.and_then(|e| record::decode(&e.payload, self.enc)))
    }
}

/// A pragma's number as SQLite's sqlite3Atoi reads it (sqlite3GetInt32): an optional sign, decimal
/// digits up to the first other character, or 0x and up to 8 hex digits; 0 when there is no
/// number or it doesn't fit in 32 bits.
fn atoi32(z: &str) -> i32 {
    let b = z.as_bytes();
    let (neg, mut i) = match b.first() {
        Some(b'-') => (true, 1),
        Some(b'+') => (false, 1),
        _ => (false, 0),
    };
    if i == 0 && b.len() > 2 && b[0] == b'0' && (b[1] | 0x20) == b'x' && b[2].is_ascii_hexdigit() {
        let mut j = 2;
        while b.get(j) == Some(&b'0') {
            j += 1;
        }
        let mut u: u32 = 0;
        let mut k = 0;
        while k < 8 && b.get(j + k).is_some_and(|c| c.is_ascii_hexdigit()) {
            u = u * 16 + (b[j + k] as char).to_digit(16).unwrap_or(0);
            k += 1;
        }
        return if u & 0x8000_0000 == 0 && !b.get(j + k).is_some_and(|c| c.is_ascii_hexdigit()) { u as i32 } else { 0 };
    }
    if !b.get(i).is_some_and(|c| c.is_ascii_digit()) {
        return 0;
    }
    while b.get(i) == Some(&b'0') {
        i += 1;
    }
    let mut v: i64 = 0;
    let mut k = 0;
    while k < 11 && b.get(i + k).is_some_and(|c| c.is_ascii_digit()) {
        v = v * 10 + i64::from(b[i + k] - b'0');
        k += 1;
    }
    if k > 10 || v - i64::from(neg) > 2_147_483_647 {
        return 0;
    }
    (if neg { -v } else { v }) as i32
}

/// A pragma's yes or no as SQLite's sqlite3GetBoolean reads it (getSafetyLevel): a number is
/// yes when its sqlite3Atoi isn't 0, else on / yes / true, off / no / false; anything else is no.
fn pragma_boolean(z: &str) -> bool {
    if z.as_bytes().first().is_some_and(|c| c.is_ascii_digit()) {
        return atoi32(z) != 0;
    }
    ["on", "yes", "true"].iter().any(|w| w.eq_ignore_ascii_case(z))
}

/// A pragma's answer from an attached (or the temporary) database, which calls itself "main":
/// its name instead, where SQLite's would show it (table_list's schema column; integrity_check's
/// "*** in database main ***").
fn rename_main(r: &mut QueryResult, name: &str, shown: &str) {
    match name {
        "table_list" => {
            for row in &mut r.rows {
                if let Some(Value::Text(s)) = row.first_mut() {
                    if s == "main" {
                        *s = shown.to_string();
                    }
                }
            }
        }
        "integrity_check" | "quick_check" => {
            for row in &mut r.rows {
                if let Some(Value::Text(s)) = row.first_mut() {
                    if s.contains("*** in database main ***") {
                        *s = s.replace("*** in database main ***", &format!("*** in database {shown} ***"));
                    }
                }
            }
        }
        _ => {}
    }
}
