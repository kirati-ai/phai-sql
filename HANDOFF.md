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

## 2026-11-27: stage 2 (SQL that reads) written

`Database::query(sql, params)` returns a `QueryResult { columns, rows }`. `query_each` hands rows
to a callback as they are made.

### What is built (src/sql/)

| File | What |
|---|---|
| `lexer.rs` | Tokens for both dialects: `"x"`, `[x]`, `` `x` ``, strings, blobs, numbers, `?`, `?N`, `:name`, `@name`, `$name` |
| `parser.rs` | Recursive descent per sqlite.org/lang.html (details below) |
| `convert.rs` | Affinities, text to number (SQLite's rules), CAST, the order of values with BINARY / NOCASE / RTRIM, reals as text (`%!.15g`) |
| `func.rs` | Scalar functions, `printf`/`format`, LIKE/GLOB, and the aggregates (list below) |
| `datetime.rs` | `date`, `time`, `datetime`, `julianday`, `unixepoch` and `strftime`, with the modifiers listed below |
| `exec.rs` | The planner and the executor (details below) |

The parser reads:
- SELECT with DISTINCT, joins (inner, LEFT, NATURAL, USING), WHERE, GROUP BY, HAVING
- UNION [ALL], INTERSECT, EXCEPT
- ORDER BY with COLLATE and NULLS FIRST/LAST; LIMIT/OFFSET and `LIMIT a, b`
- WITH (not recursive), VALUES, subqueries, CASE, CAST, `IS [NOT] DISTINCT FROM`
- MySQL's `<=>`, `SHOW TABLES`, `SHOW COLUMNS FROM`, `DESCRIBE`
- Statements that write are refused with a clear error until stage 3.

The functions are:
- abs, coalesce, ifnull, iif/if, nullif, length, octet_length, lower, upper, substr/mid, left,
  right, trim, ltrim, rtrim, replace, instr, hex, unhex, quote, typeof, round, sign, scalar
  max/min, char, unicode, zeroblob, concat, concat_ws, like, glob, random, randomblob,
  printf/format
- the aggregates count, sum, total, avg, min, max, group_concat/string_agg, with DISTINCT;
  sum, total and avg use Kahan-Babuska-Neumaier summation as SQLite does

The date and time modifiers are: ± days, hours, minutes, seconds, months and years;
start of day, month and year; weekday N; unixepoch; julianday; auto; subsec.

The planner:
- resolves names, including result aliases in WHERE, GROUP BY, HAVING and ORDER BY (as
  SQLite allows), and correlated references to outer queries
- checks each condition at the first join level where everything it reads is known
- seeks by rowid (`=` and ranges) and by an index's leading columns (`=`)
- decodes only the columns a query reads
- counts `count(*)` of a whole table from page headers

The executor:
- pushes rows out as they are made: `LIMIT 50` without ORDER BY reads about 50 rows
- groups in key order, and takes bare columns from the min()/max() row as SQLite does
- runs DISTINCT, compounds, ORDER BY, and top-N for ORDER BY ... LIMIT
- reads views and CTEs as subqueries
- runs each uncorrelated subquery once and caches it

### What is checked

`cargo test --release`: 20 unit tests, 14 file tests, 5 SQL tests, 1 doc test, all passing. The
SQL tests compare with real SQLite, on the same file, the column names, the values and the bits
of every real:
- **150 hand-picked queries**, covering every feature above (index range seeks and top N included), with Thai text, NOCASE columns,
  numbers stored as text, NULLs, BLOBs, views, joins, groups and errors.
- **5,000 random queries**: random expressions over every column type, with every operator,
  CASE, BETWEEN, CAST and a set of functions, both in SELECT and in WHERE.

The random queries found 15 rules that were first written wrong. All are fixed, and each is
named in the code:
- a column without COLLATE still counts as BINARY when choosing a comparison's collation
- text to integer reads only leading digits (`'382E30'` gives 382)
- `abs(text)` gives a real
- `CAST(real AS NUMERIC)` stays real
- `round()` and `%.2f` round the exact decimal digits, half away from zero
- `concat_ws` skips empty strings
- printf widths count bytes
- `substr()` of an empty blob is NULL
- `rowid` takes the INTEGER PRIMARY KEY column's name
- KBN summation

### Speed (examples/bench_db.rs, this computer, the best of 3)

The first version (2026-11-27 morning) was 5-8× slower than SQLite on full scans. The same day:
- **Rows go straight into the join's slots:** `record::decode_each` in one pass, with no vectors
  in between.
- **Only the columns a query reads are decoded.**
- **Comparisons, IS, BETWEEN, IN and LIKE read values where they are** (`eval_cow`), copying
  only when an affinity changes them.
- **LIKE takes its usual shapes without building anything:** `'abc'`, `'abc%'`, `'%abc'`,
  `'%abc%'`.
- **One-argument aggregates step without a vector.** A group's row is kept only when the result
  reads bare columns.
- **`count(*)` of a table counts page headers.**
- **ORDER BY ... LIMIT N keeps the N best rows in order**, turning others away with one
  comparison.
- **Index range seeks:** `=` on the leading columns, then `<`, `<=`, `>` or `>=` on the next.
- **A row that fits its page is read from the page, not copied.**

1,000,000 rows:

Then three more steps:
- **Text read into reused buffers:** a row's slot keeps its String, and the next row's text is
  copied into it, with no new allocation.
- **The everyday text functions read their arguments in place:** substr, length, lower, upper,
  typeof. A group's key is built in one reused vector.
- **The page reader recycles evicted buffers**, reads 16 pages at once when a scan goes forward,
  and hashes page numbers with one multiplication.
- **ORDER BY ... LIMIT N works out a row's sort keys first** and builds the row only if it
  makes the first N.

| Query | SQLite ms | phai-database ms |
|---|---|---|
| look up by id | 0.07 | 0.01 (5× faster) |
| look up by an indexed name | 0.08 | 0.02 |
| first screen of 50 rows | 0.16 | 0.04 |
| jump to the middle (id range), 50 rows | 0.16 | 0.05 |
| count of names in an index range | 6.0 | 12.8 (2.1×) |
| count(*) | 144 | 275 (1.9×) |
| sum and avg over all rows | 811 | 1,089 (1.3×) |
| a filter without an index | 761 | 1,377 (1.8×) |
| GROUP BY month over all rows | 6,071 | **4,763 (0.8×, faster than SQLite)** |
| a sort without an index, top 10 | 875 | 1,601 (1.8×) |

**Every query is within the blueprint's 3× of SQLite, and what a data grid needs is faster than
SQLite.**

**Peak memory** (`bench_db 10000000 --mem`, phai-database alone, peak working set): about
14 MB for count, sum/avg, GROUP BY and a top-10 sort over 10M rows. That is the 8 MB page cache
and little else: memory follows the budget, not the table.

A full sort of all 10M rows, streamed with `query_each`, goes through **`src/sql/spill.rs`**:
- rows are held up to `temp_memory` (64 MB by default; `Database::set_temp_memory`)
- then sorted and written to a temporary file as a run
- at the end the runs are merged, with ties kept in arrival order
- the files are removed when done (a test checks)
- they aren't encrypted yet; that comes with stage 4.5
- **10M rows sorted in 15 s with a peak of 93 MB**, within the blueprint's 64 MB budget + 8 MB cache + 32 MB. The first estimate of a row's cost let it reach 120 MB; now fixed.

**A correctness hole found and fixed during the speed work.** An index seek was used even when the
comparison applies an affinity to the indexed column's own value. Example: a column without
affinity holding '5', compared with an INTEGER column, where SQLite turns '5' into 5. The index
holds '5' among the text, so the seek missed it: 0 rows instead of SQLite's 105. Such terms no
longer steer seeks. The test that shows it is in tests/sql.rs, and it fails on the code before
the fix.

### Not done yet in stage 2

**SQL:**
- WITH RECURSIVE, window functions (OVER/FILTER), RIGHT and FULL joins, row values, the JSON
  operators `->` / `->>` and json functions
- the 'localtime' and 'utc' modifiers, which need the time zone
- EXPLAIN QUERY PLAN

**Planning:**
- an index with `IN (...)`, or with `BETWEEN` (written as `>=` and `<=` it seeks)
- seeks through SQLite's own indexes (`sqlite_autoindex_*`) and through a WITHOUT ROWID table's
  key
- (done: reading from a covering index without the table)
- `ANALYZE` statistics

**Memory:**
- ORDER BY spills to disk. GROUP BY and DISTINCT still hold their groups in memory: fine for
  the 12 groups of a month report, not for millions of distinct keys. They should become
  sort-then-group through the same sorter.
- compounds (UNION and so on) hold their rows in memory.

**Tests:**
- sqllogictest. First check its licence.
- `bench_db` at 10M and 100M rows.

**Studio:**
- the grid's virtual mode and the Server Explorer reading `.phdb` through phai-database. This is
  Studio work.

**Known differences, kept on purpose or for later:**
- **Text that isn't valid UTF-8 becomes U+FFFD**, because `Value::Text` is a String. SQLite keeps
  the bytes. To match it, Text would hold bytes.
- **Which spelling a NOCASE group shows.** SQLite leaves the choice of row open, and so does
  phai-database.

### Next (reading)

1. GROUP BY and DISTINCT through the spilling sorter, and a run at 100M rows.
2. sqllogictest (check its licence first), and the rest of stage 1's corpus and `cargo-fuzz`.
3. Then stage 3, writing: the B-tree insert and balance, the rollback journal, the crash test.

## Rules

- Commit locally; push only when the owner says so.
- No MySQL or MariaDB source code is ever read; the server is written from protocol documents.
- Cryptography only from RustCrypto, never our own.
- Every file the engine writes must pass SQLite's `PRAGMA integrity_check`.

## Rules SQLite follows that the random tests found while speeding up (2026-11-27)

- **`%` with any non-integer operand** takes each operand's integer as sqlite3_value_int64 gives
  it, so text counts by its leading digits (`'42616E676…'` is 42616, not a real that
  overflowed). The answer is a real.
- **A function's result doesn't take on its argument column's collation.** Only a written
  COLLATE carries up through expressions; CAST and unary `+` keep a column's own collation.
- **`substr()` reads text only up to its first NUL**, as `length()` does.
- **SQLite's spaces around numbers include the vertical tab** (0x0b), which Rust's
  `is_ascii_whitespace` leaves out.

## 2026-11-27: stage 3 (writing) written

`Database::open_writable(path)`, `Database::create(path)` (a new `.phdb`, marked as Phai's),
`Database::in_memory()`. `db.execute(sql, params)` runs statements that change the database;
`query()` stays for reading. Outside BEGIN ... COMMIT each statement is its own transaction.

### What is built

| File | What |
|---|---|
| `src/storage.rs` | Files and memory can be written: `write_at`, `set_len`, `sync` |
| `src/file/pager.rs` | A write transaction: changed pages kept apart until commit, new pages appended (the lock page skipped), a snapshot for rolling back one statement |
| `src/file/journal.rs` | The rollback journal in SQLite's format: originals written and flushed before the database is touched, checksums, playback of a hot journal |
| `src/file/write.rs` | B-tree changes: cells with overflow pages, the freelist (trunks and leaves), insert and delete in table and index trees, SQLite-style balancing (a page and up to two siblings redistributed; the root grows and shrinks), freeing a whole tree |
| `src/file/record.rs` | `encode`: records with the smallest serial types |
| `src/database.rs` | Opening for writing, plays back a hot journal first; commit (journal, flush, write, flush, delete the journal); rollback; the schema reloaded after DDL |
| `src/sql/parser.rs` | INSERT [OR ...] / REPLACE, UPDATE [OR ...], DELETE, CREATE TABLE/INDEX/VIEW, DROP, ALTER TABLE ADD COLUMN, BEGIN/COMMIT/END/ROLLBACK, several statements separated by `;` |
| `src/sql/dml.rs` | The statements (details below) |
| `src/testing.rs` | Fault injection for the crash test (hidden) |

The statements handle:
- rowids and INTEGER PRIMARY KEY; AUTOINCREMENT with sqlite_sequence (a rowid OR IGNORE skips
  is used up, as in SQLite)
- column affinity on what is stored; DEFAULT (literals and expressions such as
  CURRENT_TIMESTAMP)
- NOT NULL, CHECK, UNIQUE (including SQLite's own sqlite_autoindex_* indexes, found by
  constraint order), STRICT types
- OR IGNORE and OR REPLACE
- every index kept on INSERT, UPDATE and DELETE
- a failed statement leaves no trace

### What is checked

`cargo test --release`: 20 unit, 14 file, 6 SQL, **7 writing**, 1 doc test, all passing.

`tests/write.rs` runs the same statements on a SQLite file and a phai-database file. Both must
succeed or fail together, the rows must be the same in the end, and phai-database's file must
pass SQLite's own **`PRAGMA integrity_check`**:
- **tables, rows and indexes:** 400 rows with Thai text, 3,000-character values and overflow, on
  1 KB pages; DESC and NOCASE indexes; a UNIQUE pair; UPDATE, DELETE and rowid changes
- **constraints and conflicts:** NOT NULL, UNIQUE, CHECK, OR IGNORE / OR REPLACE,
  AUTOINCREMENT, DEFAULT expressions, ADD COLUMN, views, CREATE/DROP, IF [NOT] EXISTS, and the
  errors in all of them
- **transactions:** ROLLBACK, a failing statement inside BEGIN, COMMIT
- **1,500 random inserts, updates and deletes on 512-byte pages** (splits and merges all the
  time)
- **changing a file SQLite made**, with its UNIQUE autoindex
- **a new `.phdb`:** SQLite reads it and sees the Phai mark
- **the crash test:** a transaction (INSERT ... SELECT, UPDATE, DELETE) is cut at every write
  it makes, in turn, with the cut write torn in half. After each cut, the file opened again must
  pass integrity_check and hold exactly the old rows or exactly the new ones. SQLite plays the
  hot journal back on half the runs and phai-database on the other half. All pass.

The crash test simulates a process killed mid-write, with the cut write torn. It does not
simulate the OS losing writes that were never flushed (a real power cut). The commit flushes in
SQLite's order, but that order is only checked by reading the code.

### Speed of writing (examples/bench_write.rs, 100,000 rows, one index)

The first version was 61× SQLite on inserts. The same day:
- **A failed statement inside BEGIN** is undone from the pages it changed. Before, a copy of the
  whole transaction was taken before every statement, which grew with the transaction.
- **The walk down reads keys in place** (`Tree::locate`). A cell that fits its leaf goes into the
  free gap, a removed cell's room becomes a freeblock, and a replaced row is changed in place.
  Freeblocks follow SQLite's freeSpace(): kept in order, merged with neighbours within 3 bytes,
  and added to the gap at the start of the content area. Every cell takes at least 4 bytes, as
  SQLite counts them.
- **Balancing spreads cells evenly** over the pages it makes. Before, it filled each page to the
  brim, so the next insert split it again. Appends at the right end of a table still fill pages
  full, as SQLite's quick balance does.
- **Balancing plans by sizes and moves cells;** cells point into the page they came from
  (`Cell::Ref`), so nothing is copied before a page is written.
- **Index entries are compared side by side in place** (`record::RawIter`), with text compared
  as bytes (`Coll::compare_bytes`).
- **Each statement is parsed once and kept**, and run by reference. Each table's indexes,
  AUTOINCREMENT and CHECKs are worked out once per schema (`Database::memo`). `VALUES` of
  literals and parameters are filled in without planning a SELECT.

Then, to get inserts under 3×:
- **A one-row INSERT keeps no undo record.** Every constraint is checked before it writes
  anything, so if it fails it has changed nothing. Tables with AUTOINCREMENT still keep one,
  because the sequence moves first. An I/O error mid-write inside BEGIN rolls back the whole
  transaction.
- **Pages this transaction already changed are changed where they are** (`Pager::modify`), with
  no copy, when nobody else holds them.
- **A rowid made as the largest plus one isn't checked for a clash.**
- **Balancing rebuilds only the parent's cells around the siblings it changed.** Before, it
  rebuilt all of them, about 300 small allocations each time.
- **When the redistributed pages would come out more than about two thirds full, balancing adds
  one more page.** Random index inserts then don't balance the same pages again a few inserts
  later. Measured: index balancing went from 339 ms to 23 ms over 100,000 inserts.

Three runs on this computer (SQLite's own times vary from about 290 to 370 ms here):

| What | SQLite ms | phai-database ms |
|---|---|---|
| insert all in one transaction | 294-369 | 771-901 (**2.4-2.9×**) |
| update a tenth | 91-142 | 218-319 (1.5-2.6×) |
| delete a tenth | 107-203 | 90-128 (0.6-1.2×, sometimes faster than SQLite) |

**Inserts, updates and deletes are all within the blueprint's 3×.**

The price: pages keep more room, so **the file is larger**. 90,000 rows with one index take
7.3 MB, against SQLite's 5.7 MB (+28%). VACUUM, not written yet, would pack them.

Next, if more speed is wanted:
- **A plan kept for UPDATE and DELETE statements,** which still plan their WHERE each time
  (about 6 µs).
- **A balance that edits pages in place**, as SQLite's does.

### Not done yet in stage 3

**SQL:**
- ALTER TABLE RENAME / DROP COLUMN, VACUUM, SAVEPOINT, upsert (ON CONFLICT), RETURNING,
  UPDATE ... FROM, CREATE TABLE ... AS, TEMP tables
- OR FAIL and OR ROLLBACK behave like ABORT

**Tables and indexes it refuses to write rather than get wrong:**
- WITHOUT ROWID tables
- tables with triggers, partial indexes or indexes on expressions
- auto-vacuum files

**Constraints:** foreign keys are not enforced. SQLite doesn't enforce them either unless
`PRAGMA foreign_keys = ON`, which isn't supported yet.

**Speed and memory:**
- `CREATE INDEX` inserts entries one by one. The blueprint's bottom-up build would be faster.
- `DELETE` without WHERE deletes row by row.

**Locks (stage 4):** only one program may write at a time.

**Tests:** sqllogictest; the stage 1 corpus; cargo-fuzz of pages, SQL and journals.

**Studio:** editing `.phdb` in the grid through phai-database (behind a preview switch). This is
Studio work.
