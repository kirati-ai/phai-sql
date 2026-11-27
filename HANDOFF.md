# Where phai-database stands

Read this first in every new session. The plan is in docs/blueprint.md. This file says what is
built, what is checked and what comes next.

## 2026-11-27: project made, stage 1 (reading) written

The owner asked for the engine to be its own project, at D:\Project.Rust\phai-database, apart from
Phai Studio (D:\Project.NET\phai-studio). The blueprint moved here from Studio's
docs/phai-database.md. Studio's docs/standards.md and docs/viewer3d-plan.md point here.

### What is built

| File | What |
|---|---|
| `src/file/varint.rs` | SQLite varints, read (and write, for tests and later stages) |
| `src/file/header.rs` | The 100-byte header, checked; `PHAI_APPLICATION_ID` = 0x50484149 |
| `src/file/record.rs` | Records: every serial type; UTF-8 and UTF-16 text |
| `src/file/pager.rs` | Pages, through a cache of a fixed size (2,000 pages by default; oldest out first) |
| `src/file/btree.rs` | In-order walks of table and index B-trees, overflow chains, loop and depth guards |
| `src/schema.rs` | sqlite_schema; enough of `CREATE TABLE` for columns, types, affinity, DEFAULTs, the rowid alias, WITHOUT ROWID key order and generated columns |
| `src/database.rs` | `Database::open` / `from_storage`, `tables`, `rows`, `index_entries`, `views`; refuses a file with pending `-wal` changes or a hot journal |
| `src/storage.rs` | `Storage`: a file (read-only) or bytes in memory |
| `examples/dump.rs` | Prints what is read from a file |
| `examples/verify.rs` | Compares every table with real SQLite and prints no values |

What reading does, as SQLite does:
- `INTEGER PRIMARY KEY` columns (stored as NULL) read as the rowid.
- Columns added by `ALTER TABLE ADD COLUMN` read as their DEFAULT in older rows.
- REAL columns stored as integers read as reals.

### What is checked

- **`cargo test --release`: 12 unit tests, 14 tests against real SQLite, 1 doc test, all
  passing.** The SQLite tests cover:
  - every serial type and integer size, reals including -0.0, Thai text, emoji, empty strings,
    NULL, BLOBs
  - 3,000-row tables at page sizes 512, 1024, 4096, 8192 and 65536, with overflow in tables and
    in index interior pages, deleted and updated rows, and index entries compared in order
  - the rowid alias and added columns with DEFAULTs
  - WITHOUT ROWID tables (key first, composite keys)
  - UTF-16le and UTF-16be files
  - auto_vacuum FULL, INCREMENTAL and NONE, with free pages
  - quoted Thai names, comments, views, triggers, AUTOINCREMENT
  - stored generated columns (read) and virtual ones (refused)
  - a 1.5 MB BLOB on a 512-byte-page chain
  - pending-WAL files refused, then read after checkpointing
  - FTS5 virtual tables listed but refused, their shadow tables read
  - the Phai mark
  - 3,000 randomly damaged copies of a file that must never panic
- **Real files.** 48 SQLite files that Visual Studio wrote on this computer (its Copilot
  indexes, under D:\Project.NET\*\.vs) were copied to the scratchpad and verified:
  - 44 are the same as SQLite in every table, the largest with 201,228 rows.
  - 4 were refused because they still had changes in their `-wal` file, as designed.
  - The virtual tables in them were skipped.

### Not done yet in stage 1 (the blueprint's "done when" and "safe when")

- **Files from DB Browser for SQLite, Python and an Android app** in the test corpus. So far they
  come from rusqlite and from Visual Studio.
- **Real fuzzing with `cargo-fuzz`** for hours, beyond the 3,000 mutations in the tests.
- **No locks are taken.** Reading a file while another program writes to it may give an
  inconsistent read. Locks come with stage 4, as the blueprint says.
- **The cache evicts the oldest page, not the least recently used.** That is correct, only
  slower on big files; replace it with a clock or LRU when measuring with `bench_db`.

### Next

1. Finish stage 1's corpus (DB Browser, Python, Android files) and set up `cargo-fuzz`.
2. Stage 2, SQL that reads:
   - the lexer and parser for both dialects, following sqlite.org/lang.html
   - name resolution
   - the iterator executor: scan, seek by rowid and by index, filter, project, sort with
     spilling, group, join, limit
   - expressions with affinity and three-valued NULL logic
   - the core, aggregate and date functions
   - Then sqllogictest. First check its licence, as the blueprint's "Check first" says.

## Rules

- Commit locally; push only when the owner says so.
- No MySQL or MariaDB source code is ever read; the server is written from protocol documents.
- Cryptography only from RustCrypto, never our own.
- Every file the engine writes must pass SQLite's `PRAGMA integrity_check`.
