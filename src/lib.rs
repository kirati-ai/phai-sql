//! phai-sql: Phai's own database engine, in Rust.
//!
//! A `.phdb` file is byte for byte a SQLite 3 file, so SQLite's published file format is the
//! blueprint (docs/blueprint.md) and real SQLite is the referee in the tests.
//!
//! Stage 1, which this is, reads: any SQLite file's header, its schema, every table's rows and
//! every index's entries, without SQLite. Nothing is written yet. A file this stage can't read
//! correctly is refused with the reason, never half-read.
//!
//! ```no_run
//! let db = phai_sql::Database::open("shop.phdb")?;
//! for row in db.rows("customers")? {
//!     println!("{:?}", row?.values);
//! }
//! # Ok::<(), phai_sql::Error>(())
//! ```

mod counters;
mod database;
mod error;
mod keyslots;
pub mod file;
mod schema;
#[cfg(any(windows, unix))]
pub mod server;
mod stack;
mod sql;
mod storage;
#[doc(hidden)]
pub mod testing;
mod value;

pub use database::{CheckpointMode, Database, Key, Role, IndexEntries, QueryResult, Row, Rows, DEFAULT_BUSY_TIMEOUT_MS, DEFAULT_CACHE_PAGES, DEFAULT_TEMP_MEMORY};
pub use error::{Error, Result};
pub use sql::exec::PlanStep;
pub use keyslots::{KeySlots, SlotInfo, SlotKind};
pub use file::header::{Header, TextEncoding, PHAI_APPLICATION_ID};
pub use schema::{affinity_of, Affinity, Column, FkAction, ForeignKey, Generated, Index, IndexColumn, Table, View};
#[cfg(any(windows, unix))]
pub use storage::FileStorage;
pub use storage::{Lock, MemoryStorage, Storage};
pub use value::Value;

/// Each statement of a script, its own text, in order: split at the `;` that end statements, not
/// at those in a string, a comment or a trigger's `BEGIN ... END`. For a program that runs a
/// script a statement at a time (each with its own result), as `sqlite3_prepare`'s tail does.
/// A syntax error anywhere in the script is the error, and nothing is split.
///
/// ```
/// let s = phai_sql::split_statements("CREATE TABLE t (a); SELECT ';' FROM t;").unwrap();
/// assert_eq!(s, ["CREATE TABLE t (a)", "SELECT ';' FROM t"]);
/// ```
pub fn split_statements(sql: &str) -> Result<Vec<&str>> {
    sql::parser::statement_texts(sql)
}

/// A REAL as SQLite writes it as text (`CAST(x AS TEXT)`, the sqlite3 shell): always with a
/// decimal point, the exponent form below 1e-4 and from 1e17 - `25.0`, `0.1`, `1.0e+20`. For a
/// program that shows values as SQLite's tools do.
///
/// ```
/// assert_eq!(phai_sql::real_to_text(25.0), "25.0");
/// assert_eq!(phai_sql::real_to_text(1e20), "1.0e+20");
/// ```
pub fn real_to_text(r: f64) -> String {
    sql::convert::real_to_text(r)
}
