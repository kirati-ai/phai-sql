//! A database opened for reading: its header, its schema, and iterators over tables and indexes.

use crate::error::{corrupt, Error, Result};
use crate::file::btree::Scan;
use crate::file::header::{Header, TextEncoding};
use crate::file::pager::Pager;
use crate::file::record;
use crate::schema::{self, Affinity, Index, Table, View};
use crate::storage::Storage;
use crate::value::Value;
pub use crate::sql::exec::QueryResult;

/// Bytes a sort holds in memory by default before spilling to disk: 64 MB.
pub const DEFAULT_TEMP_MEMORY: usize = 64 << 20;

/// Pages kept in memory by default: 2,000 (8 MB with 4 KB pages), whatever the file's size.
pub const DEFAULT_CACHE_PAGES: usize = 2000;

/// A rollback journal's first bytes. A journal that starts with them may hold a transaction that
/// was cut off.
const JOURNAL_MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];

pub struct Database {
    /// Bytes a sort may hold in memory before it writes runs to a temporary file.
    temp_memory: std::cell::Cell<usize>,
    pager: Pager,
    header: Header,
    tables: Vec<Table>,
    indexes: Vec<Index>,
    views: Vec<View>,
}

/// One row of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// None for a WITHOUT ROWID table.
    pub rowid: Option<i64>,
    /// One value per column, in the table's column order.
    pub values: Vec<Value>,
}

impl Database {
    /// Opens a SQLite or `.phdb` file for reading.
    ///
    /// Refused, with the reason: a file whose newest changes are still in its `-wal` file (stage 4
    /// reads those), and a file with a hot journal (a transaction that was cut off, which SQLite
    /// rolls back the next time it opens the file).
    #[cfg(any(windows, unix))]
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Database> {
        let path = path.as_ref();
        let side = |ext: &str| {
            let mut s = path.as_os_str().to_owned();
            s.push(ext);
            std::path::PathBuf::from(s)
        };
        if std::fs::metadata(side("-wal")).is_ok_and(|m| m.len() > 0) {
            return Err(Error::Unsupported(
                "the newest changes are still in the -wal file beside it (WAL mode, read from stage 4). Close the program using it, or open it once with SQLite, so they are written into the file".into(),
            ));
        }
        if let Ok(j) = std::fs::read(side("-journal")) {
            if j.len() >= 8 && j[..8] == JOURNAL_MAGIC {
                return Err(Error::Unsupported(
                    "a transaction was cut off (a hot journal is beside it). Open it once with SQLite, which rolls the transaction back".into(),
                ));
            }
        }
        Database::from_storage(Box::new(crate::storage::FileStorage::open_read_only(path)?), DEFAULT_CACHE_PAGES)
    }

    /// Opens a database read from any storage, with a cache of `cache_pages` pages.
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
        let pager = Pager::new(storage, header.page_size as usize, page_count, cache_pages);
        let (mut tables, mut indexes, mut views) = (Vec::new(), Vec::new(), Vec::new());
        for entry in Scan::new(&pager, header.usable_size() as usize, 1, false) {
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
                "table" => tables.push(schema::table(name, root, sql.unwrap_or_default())),
                "index" => {
                    let (columns, partial) = sql.as_deref().map(schema::parse_index).unwrap_or((None, false));
                    indexes.push(Index { name, table: tbl_name, root, sql, columns, partial })
                }
                "view" => views.push(View { name, sql: sql.unwrap_or_default() }),
                _ => {} // triggers: nothing to read in stage 1
            }
        }
        Ok(Database { temp_memory: std::cell::Cell::new(DEFAULT_TEMP_MEMORY), pager, header, tables, indexes, views })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub(crate) fn pager(&self) -> &Pager {
        &self.pager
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

    /// The tables, in the order sqlite_schema lists them (virtual ones included, marked
    /// unsupported).
    pub fn tables(&self) -> &[Table] {
        &self.tables
    }

    pub fn indexes(&self) -> &[Index] {
        &self.indexes
    }

    pub fn views(&self) -> &[View] {
        &self.views
    }

    /// A table by name, ignoring ASCII case as SQLite does.
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    pub fn index(&self, name: &str) -> Option<&Index> {
        self.indexes.iter().find(|i| i.name.eq_ignore_ascii_case(name))
    }

    /// Every row of a table, in rowid order (primary key order for WITHOUT ROWID), read as they
    /// are needed.
    pub fn rows(&self, table: &str) -> Result<Rows<'_>> {
        let t = self.table(table).ok_or_else(|| Error::NoSuchTable(table.into()))?;
        if let Some(why) = &t.unsupported {
            return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
        }
        Ok(Rows { scan: Scan::new(&self.pager, self.header.usable_size() as usize, t.root, t.without_rowid), table: t, enc: self.header.text_encoding })
    }

    /// Every entry of an index in key order, as stored: the indexed values, then the rowid (or
    /// the primary key for a WITHOUT ROWID table). No affinity is applied.
    pub fn index_entries(&self, index: &str) -> Result<IndexEntries<'_>> {
        let i = self.index(index).ok_or_else(|| Error::NoSuchTable(index.into()))?;
        if i.root == 0 {
            return Err(Error::Unsupported(format!("index {} has no pages", i.name)));
        }
        Ok(IndexEntries { scan: Scan::new(&self.pager, self.header.usable_size() as usize, i.root, true), enc: self.header.text_encoding })
    }
}

/// The rows of one table.
pub struct Rows<'a> {
    scan: Scan<'a>,
    table: &'a Table,
    enc: TextEncoding,
}

impl Iterator for Rows<'_> {
    type Item = Result<Row>;

    fn next(&mut self) -> Option<Result<Row>> {
        let entry = match self.scan.next()? {
            Ok(e) => e,
            Err(e) => return Some(Err(e)),
        };
        Some(record::decode(&entry.payload, self.enc).and_then(|stored| assemble(self.table, entry.rowid, stored)))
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
