//! A database: its header, its schema, reading tables and indexes, and (stage 3) changing them in
//! transactions that reach the file through a rollback journal.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use crate::error::{corrupt, Error, Result};
use crate::file::btree::Scan;
use crate::file::header::{Header, TextEncoding, MAGIC, PHAI_APPLICATION_ID};
use crate::file::pager::Pager;
use crate::file::{journal, record};
use crate::schema::{self, Affinity, Index, Table, View};
use crate::storage::Storage;
use crate::value::Value;
pub use crate::sql::exec::QueryResult;

/// Bytes a sort holds in memory by default before spilling to disk: 64 MB.
pub const DEFAULT_TEMP_MEMORY: usize = 64 << 20;

/// Pages kept in memory by default: 2,000 (8 MB with 4 KB pages), whatever the file's size.
pub const DEFAULT_CACHE_PAGES: usize = 2000;

/// The SQLite version number phai-database writes into the header of files it changes (offset
/// 96). It is the file format's version, which phai-database follows.
const WRITER_VERSION: u32 = 3_046_001;

/// The tables, indexes and views, as sqlite_schema lists them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Schema {
    pub tables: Vec<Table>,
    pub indexes: Vec<Index>,
    pub views: Vec<View>,
    /// Triggers' names and their tables.
    pub triggers: Vec<(String, String)>,
}

pub struct Database {
    /// Bytes a sort may hold in memory before it writes runs to a temporary file.
    temp_memory: Cell<usize>,
    pager: Pager,
    header: RefCell<Header>,
    schema: RefCell<Rc<Schema>>,
    /// The rollback journal's path, for a file opened for writing.
    journal: Option<PathBuf>,
    /// Why this database can't be written, if it can't.
    read_only: Option<String>,
    /// Inside BEGIN ... COMMIT.
    explicit: Cell<bool>,
    /// Statements already parsed, by their text.
    pub(crate) parsed: RefCell<std::collections::HashMap<String, Rc<Vec<crate::sql::ast::Stmt>>>>,
    /// What writing needs to know about each table, worked out once (cleared when the schema
    /// changes).
    pub(crate) memo: RefCell<std::collections::HashMap<String, Rc<dyn std::any::Any>>>,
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
    /// Refused, with the reason: a file whose newest changes are still in its `-wal` file (stage 4
    /// reads those), and a file with a hot journal (a transaction that was cut off; opening it
    /// for writing rolls that back).
    #[cfg(any(windows, unix))]
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        Self::refuse_wal(path)?;
        if let Ok(j) = crate::storage::FileStorage::open_read_only(&side(path, "-journal")) {
            if journal::is_hot(&j) {
                return Err(Error::Unsupported(
                    "a transaction was cut off (a hot journal is beside it). Open it for writing, or with SQLite, to roll the transaction back".into(),
                ));
            }
        }
        Database::from_storage(Box::new(crate::storage::FileStorage::open_read_only(path)?), DEFAULT_CACHE_PAGES)
    }

    #[cfg(any(windows, unix))]
    fn refuse_wal(path: &std::path::Path) -> Result<()> {
        if std::fs::metadata(side(path, "-wal")).is_ok_and(|m| m.len() > 0) {
            return Err(Error::Unsupported(
                "the newest changes are still in the -wal file beside it (WAL mode, read from stage 4). Close the program using it, or open it once with SQLite, so they are written into the file".into(),
            ));
        }
        Ok(())
    }

    /// Opens a SQLite or `.phdb` file for reading and writing. A transaction that was cut off
    /// (a hot journal beside the file) is rolled back first, as SQLite does.
    ///
    /// No locks are taken yet (stage 4): only one program may write to the file at a time.
    #[cfg(any(windows, unix))]
    pub fn open_writable(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        Self::refuse_wal(path)?;
        let storage = crate::storage::FileStorage::open_read_write(path)?;
        let jpath = side(path, "-journal");
        if let Ok(j) = crate::storage::FileStorage::open_read_only(&jpath) {
            if journal::is_hot(&j) {
                journal::play_back(&j, &storage)?;
                drop(j);
                std::fs::remove_file(&jpath)?;
            } else if j.len().unwrap_or(0) == 0 {
                drop(j);
                let _ = std::fs::remove_file(&jpath);
            }
        }
        let mut db = Database::from_storage(Box::new(storage), DEFAULT_CACHE_PAGES)?;
        db.journal = Some(jpath);
        Ok(db)
    }

    /// Makes a new, empty `.phdb` (a SQLite 3 file marked as Phai's) and opens it for writing.
    /// The file must not exist yet.
    #[cfg(any(windows, unix))]
    pub fn create(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        let storage = crate::storage::FileStorage::create_new(path)?;
        storage.write_at(0, &empty_file(4096))?;
        storage.sync()?;
        drop(storage);
        Self::open_writable(path)
    }

    /// A new, empty database held in memory.
    pub fn in_memory() -> Result<Database> {
        Database::from_storage(Box::new(crate::storage::MemoryStorage::new(empty_file(4096))), DEFAULT_CACHE_PAGES)
    }

    /// Opens a database on any storage, with a cache of `cache_pages` pages.
    pub fn from_storage(storage: Box<dyn Storage>, cache_pages: usize) -> Result<Database> {
        let len = storage.len()?;
        if len < 100 {
            return Err(Error::NotADatabase(format!("it is {len} bytes, shorter than a SQLite header")));
        }
        let mut h = [0u8; 100];
        storage.read_at(0, &mut h)?;
        let header = Header::parse(&h)?;
        let file_pages = u32::try_from(len / u64::from(header.page_size)).map_err(|_| corrupt("more pages than a SQLite file can have"))?;
        if file_pages == 0 {
            return Err(corrupt("the file is shorter than one page"));
        }
        let page_count = if header.page_count_valid() { header.page_count } else { file_pages };
        let read_only = if !storage.writable() {
            Some("it was opened for reading only".to_string())
        } else if header.largest_root != 0 {
            Some("it uses auto-vacuum, whose pointer-map pages phai-database doesn't keep yet".to_string())
        } else if header.wal() {
            Some("it is in WAL mode (written from stage 4)".to_string())
        } else {
            None
        };
        let pager = Pager::new(storage, header.page_size as usize, page_count, cache_pages);
        let schema = load_schema(&pager, &header)?;
        Ok(Database {
            temp_memory: Cell::new(DEFAULT_TEMP_MEMORY),
            pager,
            header: RefCell::new(header),
            schema: RefCell::new(Rc::new(schema)),
            journal: None,
            read_only,
            explicit: Cell::new(false),
            parsed: RefCell::new(std::collections::HashMap::new()),
            memo: RefCell::new(std::collections::HashMap::new()),
        })
    }

    pub fn header(&self) -> Header {
        self.header.borrow().clone()
    }

    pub(crate) fn pager(&self) -> &Pager {
        &self.pager
    }

    pub(crate) fn schema(&self) -> Rc<Schema> {
        self.schema.borrow().clone()
    }

    /// How many bytes a sort may hold in memory before it writes to a temporary file.
    pub fn set_temp_memory(&self, bytes: usize) {
        self.temp_memory.set(bytes);
    }

    pub fn temp_memory(&self) -> usize {
        self.temp_memory.get()
    }

    /// Runs a SELECT (or MySQL's SHOW TABLES / SHOW COLUMNS / DESCRIBE) and gives all its rows.
    /// `params` fill `?`, `?N`, `:name`, `@name` and `$name` in order.
    pub fn query(&self, sql: &str, params: &[Value]) -> Result<QueryResult> {
        let mut rows = Vec::new();
        let columns = crate::sql::exec::run(self, sql, params, &mut |r| {
            rows.push(r.to_vec());
            true
        })?;
        Ok(QueryResult { columns, rows })
    }

    /// Runs a SELECT and hands each row to `f` as it is made, until `f` returns false. Gives the
    /// columns' names.
    pub fn query_each(&self, sql: &str, params: &[Value], f: &mut dyn FnMut(&[Value]) -> bool) -> Result<Vec<String>> {
        crate::sql::exec::run(self, sql, params, f)
    }

    /// Runs statements that change the database (CREATE, DROP, INSERT, UPDATE, DELETE, BEGIN,
    /// COMMIT, ROLLBACK), separated by `;`. Outside BEGIN ... COMMIT each statement is its own
    /// transaction. Gives how many rows the last statement changed.
    pub fn execute(&self, sql: &str, params: &[Value]) -> Result<usize> {
        crate::sql::dml::execute(self, sql, params)
    }

    /// Whether this database can be written, and if not, why.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    /// The tables, in the order sqlite_schema lists them (virtual ones included, marked
    /// unsupported).
    pub fn tables(&self) -> Vec<Table> {
        self.schema.borrow().tables.clone()
    }

    pub fn indexes(&self) -> Vec<Index> {
        self.schema.borrow().indexes.clone()
    }

    pub fn views(&self) -> Vec<View> {
        self.schema.borrow().views.clone()
    }

    /// A table by name, ignoring ASCII case as SQLite does.
    pub fn table(&self, name: &str) -> Option<Table> {
        self.schema.borrow().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned()
    }

    pub fn index(&self, name: &str) -> Option<Index> {
        self.schema.borrow().indexes.iter().find(|i| i.name.eq_ignore_ascii_case(name)).cloned()
    }

    /// Every row of a table, in rowid order (primary key order for WITHOUT ROWID), read as they
    /// are needed.
    pub fn rows(&self, table: &str) -> Result<Rows<'_>> {
        let t = self.table(table).ok_or_else(|| Error::NoSuchTable(table.into()))?;
        if let Some(why) = &t.unsupported {
            return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
        }
        let h = self.header();
        Ok(Rows { scan: Scan::new(&self.pager, h.usable_size() as usize, t.root, t.without_rowid), table: t, enc: h.text_encoding })
    }

    /// Every entry of an index in key order, as stored: the indexed values, then the rowid (or
    /// the primary key for a WITHOUT ROWID table). No affinity is applied.
    pub fn index_entries(&self, index: &str) -> Result<IndexEntries<'_>> {
        let i = self.index(index).ok_or_else(|| Error::NoSuchTable(index.into()))?;
        if i.root == 0 {
            return Err(Error::Unsupported(format!("index {} has no pages", i.name)));
        }
        let h = self.header();
        Ok(IndexEntries { scan: Scan::new(&self.pager, h.usable_size() as usize, i.root, true), enc: h.text_encoding })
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

    /// Reads the schema again (after CREATE, DROP or ALTER).
    pub(crate) fn reload_schema(&self) -> Result<()> {
        let h = Header::parse(self.pager.page(1)?[..100].try_into().expect("100 bytes"))?;
        let s = load_schema(&self.pager, &h)?;
        *self.header.borrow_mut() = h;
        *self.schema.borrow_mut() = Rc::new(s);
        self.memo.borrow_mut().clear();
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
        if !self.pager.has_changes() {
            return Ok(());
        }
        // The header: the change counter, the size, and the version that wrote it.
        let mut p1 = self.pager.page(1)?.to_vec();
        let counter = u32::from_be_bytes(p1[24..28].try_into().expect("4 bytes")).wrapping_add(1);
        p1[24..28].copy_from_slice(&counter.to_be_bytes());
        p1[28..32].copy_from_slice(&self.pager.page_count().to_be_bytes());
        p1[92..96].copy_from_slice(&counter.to_be_bytes());
        p1[96..100].copy_from_slice(&WRITER_VERSION.to_be_bytes());
        self.pager.put(1, p1);
        let ps = self.pager.page_size();
        let orig = self.pager.orig_count();
        let dirty = self.pager.dirty_pages();
        let db = self.pager.storage();
        if let Some(jpath) = &self.journal {
            let originals = dirty.iter().filter(|(n, _)| *n <= orig).map(|(n, _)| Ok((*n, self.pager.original(*n)?))).collect::<Result<Vec<_>>>()?;
            let j = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(jpath)?;
            drop(j);
            let jf = crate::storage::FileStorage::open_read_write(jpath)?;
            journal::write(&jf, ps, orig, &originals)?;
            drop(jf);
        }
        for (n, data) in &dirty {
            db.write_at(u64::from(n - 1) * ps as u64, data)?;
        }
        let want = u64::from(self.pager.page_count()) * ps as u64;
        if db.len()? != want {
            db.set_len(want)?;
        }
        db.sync()?;
        if let Some(jpath) = &self.journal {
            crate::testing::before_other()?;
            std::fs::remove_file(jpath)?;
        }
        self.pager.committed();
        *self.header.borrow_mut() = Header::parse(self.pager.page(1)?[..100].try_into().expect("100 bytes"))?;
        Ok(())
    }

    /// Drops the transaction's changes.
    pub(crate) fn rollback(&self) -> Result<()> {
        self.pager.rolled_back();
        self.reload_schema()
    }
}

/// An empty database file of one page: the header and an empty sqlite_schema, marked as Phai's.
fn empty_file(page_size: usize) -> Vec<u8> {
    let mut b = vec![0u8; page_size];
    b[..16].copy_from_slice(MAGIC);
    let ps = if page_size == 65536 { 1u16 } else { page_size as u16 };
    b[16..18].copy_from_slice(&ps.to_be_bytes());
    b[18] = 1; // rollback journal
    b[19] = 1;
    b[20] = 0; // reserved bytes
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
            "table" => s.tables.push(schema::table(name, root, sql.unwrap_or_default())),
            "index" => {
                let (columns, partial) = sql.as_deref().map(schema::parse_index).unwrap_or((None, false));
                s.indexes.push(Index { name, table: tbl_name, root, sql, columns, partial })
            }
            "view" => s.views.push(View { name, sql: sql.unwrap_or_default() }),
            "trigger" => s.triggers.push((name, tbl_name)),
            _ => {}
        }
    }
    Ok(s)
}

/// The rows of one table.
pub struct Rows<'a> {
    scan: Scan<'a>,
    table: Table,
    enc: TextEncoding,
}

impl Iterator for Rows<'_> {
    type Item = Result<Row>;

    fn next(&mut self) -> Option<Result<Row>> {
        let entry = match self.scan.next()? {
            Ok(e) => e,
            Err(e) => return Some(Err(e)),
        };
        Some(record::decode(&entry.payload, self.enc).and_then(|stored| assemble(&self.table, entry.rowid, stored)))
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
}

impl Iterator for IndexEntries<'_> {
    type Item = Result<Vec<Value>>;

    fn next(&mut self) -> Option<Result<Vec<Value>>> {
        Some(self.scan.next()?.and_then(|e| record::decode(&e.payload, self.enc)))
    }
}
