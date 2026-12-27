# Where phai-sql stands

> **Renamed 2026-11-27:** phai-database is now **phai-sql** (crate `phai-sql`, library `phai_sql`, folder `D:\Project.Rust\phai-sql`, GitHub `kirati-ai/phai-sql`). Files are still `.phdb`. Older entries below use the new name throughout.

Read this first in every new session. The plan is in docs/blueprint.md. This file says what is
built, what is checked and what comes next.

## 2026-11-27: project made, stage 1 (reading) written

The owner asked for the engine to be its own project, at D:\Project.Rust\phai-sql, apart from
Phai Studio (D:\Project.NET\phai-studio). The blueprint moved here from Studio's
docs/phai-sql.md. Studio's docs/standards.md and docs/viewer3d-plan.md point here.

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
  - pending-WAL files refused, then read after checkpointing (stage 4 reads them as they are)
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
- ~~No locks are taken.~~ Done in stage 4: SQLite's locks, in rollback and WAL mode.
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

| Query | SQLite ms | phai-sql ms |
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

**Peak memory** (`bench_db 10000000 --mem`, phai-sql alone, peak working set): about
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
- ~~WITH RECURSIVE~~ (done 2026-11-28), window functions (OVER/FILTER), ~~RIGHT and FULL joins~~ (done 2026-11-28), ~~row values~~ (done 2026-11-28), ~~the JSON
  operators `->` / `->>` and json functions~~ (done 2026-11-28; json_each / json_tree not)
- ~~the 'localtime' and 'utc' modifiers~~ (done 2026-11-28)
- EXPLAIN QUERY PLAN

**Planning:**
- ~~`BETWEEN`~~ and ~~`rowid IN (...)`~~ seek (done 2026-11-28); an index column with `IN (...)` doesn't yet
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
- the grid's virtual mode and the Server Explorer reading `.phdb` through phai-sql. This is
  Studio work.

**Known differences, kept on purpose or for later:**
- **Text that isn't valid UTF-8 becomes U+FFFD**, because `Value::Text` is a String. SQLite keeps
  the bytes. To match it, Text would hold bytes.
- **Which spelling a NOCASE group shows.** SQLite leaves the choice of row open, and so does
  phai-sql.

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

`tests/write.rs` runs the same statements on a SQLite file and a phai-sql file. Both must
succeed or fail together, the rows must be the same in the end, and phai-sql's file must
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
  hot journal back on half the runs and phai-sql on the other half. All pass.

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

| What | SQLite ms | phai-sql ms |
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
- ~~ALTER TABLE RENAME / DROP COLUMN~~ (done 2026-11-28), ~~VACUUM~~ (done 2026-11-28), ~~SAVEPOINT~~ (done 2026-11-28), ~~upsert (ON CONFLICT), RETURNING~~ (done 2026-11-28),
  ~~UPDATE ... FROM, CREATE TABLE ... AS~~ (done 2026-11-28), ~~TEMP tables~~ (done 2026-11-28)
- ~~OR FAIL and OR ROLLBACK behave like ABORT~~ (done 2026-11-28)

**Tables and indexes it refuses to write rather than get wrong:**
- ~~WITHOUT ROWID tables~~ (written since 2026-11-28; see below)
- tables with triggers (~~partial indexes or indexes on expressions~~: done 2026-11-28)
- ~~auto-vacuum files~~ (written since 2026-11-28; see below)

**Constraints:** ~~foreign keys are not enforced~~: done 2026-11-28, see the end of this file.

**Speed and memory:**
- `CREATE INDEX` inserts entries one by one. The blueprint's bottom-up build would be faster.
- ~~`DELETE` without WHERE deletes row by row~~: done 2026-11-28 (`Tree::clear`).

**Locks:** done in stage 4.

**Tests:** sqllogictest; the stage 1 corpus; cargo-fuzz of pages, SQL and journals.

**Studio:** editing `.phdb` in the grid through phai-sql (behind a preview switch). This is
Studio work.

## 2026-11-27: stage 4 started - other programs on the same file

SQLite and phai-sql can now use one file at the same time. Two parts are written: the
locks SQLite takes in rollback mode, and reading WAL files. Writing in WAL mode and checkpoints
came the same day (see "WAL writing" below).

### What is built

| File | What it does |
|---|---|
| `src/storage.rs` | `Lock` (None, Shared, Reserved, Exclusive) and `Storage::lock` / `unlock` / `reserved_elsewhere`. On Windows, `FileStorage` takes SQLite's byte-range locks: PENDING at 1 GB, RESERVED after it, then 510 bytes for SHARED, through LockFileEx and the same steps as os_win.c. On unix they do nothing yet. |
| `src/database.rs` | Every read takes SHARED (`begin_read` gives a guard; `Rows` and `IndexEntries` hold one until they are dropped). Before a read it looks for a hot journal: one is hot only if nobody holds RESERVED, and it is then rolled back under EXCLUSIVE. It then compares header bytes 24..44 with the last read and, if another program committed, clears the cache and reads the header again (and the schema, if its cookie moved). Writes take RESERVED at their first statement. COMMIT takes EXCLUSIVE first: PENDING keeps new readers out while the current ones finish. `set_busy_timeout` (default 5 s; SQLite's delays 1, 2, 5 … 100 ms). `Error::Busy`. `set_exclusive_locking` (SQLite's locking_mode = EXCLUSIVE). `tables()`, `table()` and the other accessors notice other programs' changes too, if the file is free at that moment. |
| `src/file/wal.rs` | Reads WAL mode, written from fileformat2.html §4 and walformat.html. It opens the `-shm`, takes DMS shared (the first connection clears the -shm), and takes a read lock as SQLite's readers do: READ(0) when everything is already copied into the file, otherwise a read mark at the end of the WAL (set if none is there), then checks that nothing moved. It keeps its own map of page to frame from the frames' headers, grown as the WAL grows and started over when the salts change. With no wal-index built, it holds WRITE and scans the -wal by checksums, continuing from the last scan. |
| `src/file/pager.rs` | Pages come from the WAL frame when the snapshot has one. Read-ahead stops at such a page. `reset()` clears the cache after another program's commit. |

Retries: on Windows, deleting or making a journal is tried again for up to about 1.4 s when it
fails because a virus scanner or the search indexer has the file open for a moment (error 5, 32,
33), as SQLite does. One run of the concurrency test in 28 failed before this was added.

### How the rules match SQLite's

- In a transaction that has already read, asking for RESERVED fails at once instead of waiting:
  a writer waiting for this read to end would wait forever.
- When a statement outside BEGIN can't get RESERVED, it lets go of everything, waits, and tries
  again.
- A COMMIT that gets BUSY writes nothing, and the transaction stays open so COMMIT can be tried
  again. Outside BEGIN, the statement is rolled back.
- In WAL mode, SHARED on the database file stays while the file is open, so the last SQLite
  connection to close doesn't delete the -wal under us. The -shm read lock goes when no read is
  in progress.
- When another program switches the file to WAL mode while we have it open, we notice and go on
  in WAL mode.
- WAL files are written too (see below).

### What is checked (tests/concurrency.rs, and three WAL tests in tests/differential.rs)

- **Locks as SQLite takes them.** SQLite holds RESERVED: we read the committed rows, and our
  write is BUSY. SQLite holds EXCLUSIVE: our read is BUSY. A `Rows` of ours is open: SQLite's
  commit is BUSY. We are writing inside BEGIN: SQLite reads, and can't BEGIN IMMEDIATE. A SQLite
  reader in the middle of a statement: our COMMIT is BUSY, and works once the reader is gone.
  SQLite's new table is seen.
- **SQLite and phai-sql writing at once.** One SQLite writer and one phai-sql writer,
  150 transactions each, every one keeping the count even and the sum at 0. A SQLite reader and
  a phai-sql reader check that after every read; SQLite's reader also runs quick_check.
  Every row arrives, integrity_check is ok, and the test passed 40+ runs in a row (4 at once
  too).
- **A live journal is left alone.** SQLite is mid-transaction with its journal on disk: we don't
  roll it back.
- **WAL reads while SQLite writes.** 1,500 SQLite transactions, with a checkpoint every 8 pages
  and a RESTART every 50 (so the WAL starts over again and again), while two phai-sql
  readers check every snapshot: thousands of reads, never half a transaction.
- **WAL files:** read with their pending frames, through a checkpoint (TRUNCATE), and from a
  copy with no -shm (by checksums). A file switched to WAL while we have it open. phai-sql
  opening first, with SQLite building the index afterwards over an empty WAL: such an index
  stores page size 0, which our first version took for a change of page size. The test catches
  that.

### What the locks cost

A statement that reads in normal locking now takes SHARED and lets it go (3.6 µs), reads the
header (1.8 µs) and looks for a hot journal (about 20 µs on this computer: Windows answers a
question about a file name slowly, even when the file isn't there). SQLite pays the same costs:

| 1M rows, ms | SQLite | phai-sql |
|---|---|---|
| look up by id (normal locking) | 0.06–0.11 | 0.05–0.07 |
| look up by id, both in exclusive locking (`bench_db -- --exclusive`) | 0.005 | 0.01 |
| look up by an indexed name, exclusive locking | 0.003 | 0.01 |

The stage 2 table above ("5× faster") compared our lock-free reads with SQLite's locked ones.
With both taking locks, lookups are about as fast as SQLite's. With both in exclusive locking,
SQLite's lookups are 2–3× faster. Scans haven't changed.

### Not done yet in stage 4

- ~~Writing in WAL mode~~: done, see below.
- **Locks on unix** (fcntl, the same bytes). They do nothing there yet.
- **The blueprint's "done when":** an hour of random work, both directions, in WAL mode too. What
  runs today is seconds per test.
- **"Safe when":** the crash test in WAL mode, with stops during checkpoints.
- **Reading a WAL -shm opened read-only** (SQLite's "unreliable shm" case). A -shm that can't be
  opened for writing is refused with the reason.
- **Lookups:** taking the lock costs more than the lookup. Exclusive locking is the answer for a
  program that has the file to itself. Studio's grid could hold one read for a whole screen
  instead of one per statement.

## 2026-11-27: stage 4 - WAL writing

phai-sql now writes files in WAL mode. SQLite reads what it writes through the wal-index
it keeps, and both programs can write the same file at the same time.

### A fix to the WAL reading first

Windows refuses ReadFile and WriteFile on bytes that another handle has locked. The -shm's
locks are taken on its bytes 120..136. phai-sql used to read the -shm header as 136 bytes,
so whenever SQLite held WRITE, the read failed and phai-sql waited for the writer. The data
stayed correct, but readers were queued behind writers. SQLite doesn't have this problem because
it maps the -shm into memory, which locks don't stop. phai-sql now reads and writes only
bytes 0..120 there, plus the hash blocks after 136; nBackfillAttempted, at 128, is left to
SQLite. In the WAL read test, reads while SQLite writes went from 3,000-14,000 per reader to
over 140,000.

### What is built (src/file/wal.rs)

- **Writing** holds the -shm's WRITE lock, inside a read that must see the newest commit:
  - The read was begun for this statement: if another program committed in between, the read
    is begun again.
  - The read was begun by an earlier statement of the transaction: the write fails at once with
    Busy (SQLite's BUSY_SNAPSHOT).
  - The database file stays SHARED; WAL writers don't lock it.
- **A commit:**
  1. Writes one frame per page, one write per frame, as SQLite does. The last frame is marked
     as the commit, with the database's size. The running checksum continues from the WAL
     header or from the last frame.
  2. Flushes the WAL.
  3. Puts each frame into the wal-index: the page number in its block, then a hash slot
     ((pgno × 383) mod 8192, linear probing). Blocks are 32 KB, holding 4,062 frames in the
     first block and 4,096 in the later ones. Entries left by a transaction that never committed
     are cleared first.
  4. Writes the index header, second copy first, with its checksum.
- **A new WAL** (no frames yet) gets a new header: salt1 + 1 and a random salt2, so frames left
  from before can't be taken for its own.
- **Restart:** when the WAL is all in the file, the read reads the file alone (READ(0)), and no
  reader holds READ(1..4), a writer starts the WAL over, as SQLite does.
- **Recovery:** when nobody has built the wal-index, the writer first builds it from its own
  checksum scan, holding WRITE, CKPT and RECOVER.
- **Checkpoints (PASSIVE):**
  - `Database::checkpoint()`, and automatically after a commit once the WAL holds 1,000 frames
    (`set_wal_autocheckpoint`).
  - It copies each page's newest frame, going no further than any reader's mark still in use.
    It holds CKPT, and READ(0) exclusive while it copies.
  - It flushes the WAL first and the file after, sets the file's size, and notes nBackfill.
- **The last connection to close** (it can lock the file EXCLUSIVE, so every other connection,
  each holding SHARED, is gone) copies the WAL in and deletes the -wal, as SQLite does.

### What is checked

- **tests/wal.rs**:
  - SQLite reads what phai-sql writes, round after round of INSERT, UPDATE and DELETE.
    SQLite and phai-sql also write in between and checkpoint, and integrity_check stays
    ok.
  - One transaction of more than 4,062 frames (into the wal-index's second block).
  - Checkpoints every 20 frames keep the WAL small by restarting it.
  - The last close copies the WAL in and deletes it.
  - Writing a WAL that nobody indexed, then SQLite reading through the index phai-sql built.
  - **The crash test in WAL mode:** a cut at every write, torn. 131 cut points in the frames
    alone, and 261 with a checkpoint after the commit (cuts while copying into the file). Every
    time, opened again by SQLite or by phai-sql, the file holds the old rows or the new
    ones, and integrity_check is ok.
- **tests/concurrency.rs:** the two-writer test runs in WAL mode too. A SQLite writer and a
  phai-sql writer, both checkpointing, with readers on both sides checking every state.
  Passed 12 runs of both files in a row.

### Speed (bench_write -- --wal, 100,000 rows, one index)

| ms | SQLite | phai-sql |
|---|---|---|
| insert all, one transaction | 257 | 542 (2.1×) |
| update a tenth | 53 | 180 (3.4×) |
| delete a tenth | 47 | 94 (2.0×) |

### Not done yet

- ~~Switching a file to WAL mode from phai-sql~~: done, see "PRAGMA" below.
- ~~FULL, RESTART and TRUNCATE checkpoints~~: done, see "Stage 4's gaps" below.
- **synchronous = NORMAL** (a flush per checkpoint instead of per commit): every commit flushes.
- The rest of the stage 4 list above: a read-only -shm. (Unix locks and the hour-long test: see
  "Stage 4's gaps" below.)

Clippy's one error, a stage 3 loop in the index delete (`write.rs`) whose body always returned,
is now a plain block. The behaviour is the same.

## 2026-11-27: PRAGMA

`PRAGMA name`, `PRAGMA name = value` and `PRAGMA name(value)`, with `main.` allowed before the
name, work through both `query` and `execute`. Each gives what SQLite gives:

| Pragma | What it does |
|---|---|
| `journal_mode` | `delete` or `wal` (`memory` for a database that isn't a file). `= WAL`: the header's versions become 2 in a journaled commit, and the file is read through a WAL from then on. `= DELETE`: waits up to the busy timeout for the file to itself (EXCLUSIVE; every other WAL connection holds SHARED), copies the WAL in, deletes the -wal and -shm, and sets the versions back to 1 in a journaled commit. Busy if other programs still have it open. Neither switch works inside a transaction or while a read is in progress. TRUNCATE, PERSIST, MEMORY and OFF are refused with the reason. A mode it doesn't know is ignored, and the mode in use comes back, as SQLite does. |
| `wal_checkpoint`, `wal_checkpoint(PASSIVE)` | busy, log, checkpointed (0, -1, -1 outside WAL mode). FULL, RESTART and TRUNCATE are refused for now. |
| `wal_autocheckpoint` | read or set (1,000 by default) |
| `busy_timeout` | read or set, in ms (the column is named `timeout`, as in SQLite) |
| `locking_mode` | `normal` or `exclusive` |

Any other pragma is refused as Unsupported. `Database::journal_mode()` reads the mode too.

Checked in tests/wal.rs:
- **journal_mode both ways.** A file made by phai-sql goes to WAL while SQLite has it open.
  SQLite follows at its next read and finds our rows in our WAL. Switching back fails with
  Busy while SQLite is open and works once it has closed. Then WAL again, in one batch with an
  INSERT, and closed last.
- **The other pragmas.** 12 statements give the same answers as SQLite's.

bench_write `--wal` now switches its file with phai-sql's own PRAGMA: inserts 2.2×,
updates 3.3×, deletes 2.3× SQLite's time.

## 2026-11-27: stage 4's gaps, and a WAL bug the soak test found

- **Checkpoints in all four of SQLite's modes.** Use `PRAGMA wal_checkpoint(PASSIVE | FULL |
  RESTART | TRUNCATE)` or `Database::checkpoint_with(CheckpointMode::…)`.
  - FULL holds WRITE and waits, up to the busy timeout, for readers of older snapshots.
  - RESTART then waits until no reader is in the WAL, and starts it over.
  - TRUNCATE also cuts the -wal to nothing.
  - The answers match SQLite's: busy is 1 when a reader is in the way. RESTART gives the frame
    counts from before it started over, and TRUNCATE gives (0, 0). `tests/wal.rs`
    `checkpoint_modes` checks this, including a SQLite reader on an old snapshot and SQLite
    truncating a WAL phai-sql wrote.
- **Locks on unix.** The same protocol through fcntl, on the same bytes, following os_unix.c:
  SHARED goes through a read lock on PENDING, and EXCLUSIVE turns the read lock into a write
  lock in place.
  - On Linux and Android these are open-file-description locks, so two connections in one
    process exclude each other, and closing one doesn't drop the other's locks. They also
    conflict with SQLite's classic POSIX locks.
  - Elsewhere they are classic POSIX locks: one connection per file per process.
  - **They compile for Linux (x86_64-unknown-linux-musl) but have not been run**: there is no
    Linux machine or WSL here. On Linux, run tests/concurrency.rs and tests/wal.rs, and
    examples/soak.rs for an hour.
- **examples/soak.rs, the blueprint's "done when".**
  - The setup: rollback mode and WAL mode at once. Per file there are a SQLite writer and a
    phai-sql writer, running random transactions (pairs inserted, moves between rows,
    deletes that put the sum back, rollbacks, rows big enough to overflow) with checkpoints in
    every mode, and a reader of each kind checking every state.
  - `-- minutes`, plus switches to narrow a failure down: SOAK_MODES, SOAK_PHAI_WRITER,
    SOAK_SQLITE_WRITER, SOAK_CKPT, SOAK_AUTO, SOAK_CKPT_EVERY, SOAK_DIR.
  - **Passed for 60 minutes.** Rollback mode: 59,426 phai-sql and 18,615 SQLite commits,
    about 600,000 reads. WAL mode: 16,180 and 153,496 commits, 70 checkpoints, about 670,000
    reads. Both files ended with integrity_check ok and a sum of 0.
- **The bug the soak test found** (within seconds, before the fix):
  1. While a read read the file alone (the WAL all copied in), the page-to-frame map wasn't
     grown.
  2. This connection's next commit then marked the map complete, skipping frames other
     programs had written meanwhile.
  3. A later read took an older frame of a page that SQLite had changed: stale rows, and
     then damage.

  The map is now brought up to date before a commit adds its own frames.
  `tests/wal.rs` `own_commit_after_reading_the_file_alone` reproduces the case in a fixed
  order (it needs a SQLite reader that blocks the restart, and a cache emptied by another
  program's commit).

## 2026-11-27: speed, the first four changes of docs/speed-research.md

1. **count(\*)** counts the full index with the fewest columns (one entry per row, far fewer
   pages), walking children left to right so read-ahead works.
2. **Scans of rowid tables use `Scan::next_row`:** the rowid and the record are borrowed from
   the page, with no Entry or Rc per row. One-byte varints are read inline.
3. **Writes allocate less:**
   - `varint::push` and `record::encode_with` write straight from the values into one buffer.
   - Index entries and records need no gathered Vec, and B-tree keys are borrowed.
   - The one-row INSERT check no longer builds its values twice.
4. **SELECTs are kept compiled by their text** (per Database, cleared whenever the schema is
   read again), so running one again skips parsing and planning.
   - **Found while adding it:** uncorrelated subqueries keep their result inside the plan. A kept
     plan would have answered from old rows, or from other parameters. Those results now carry
     the number of the run that made them.
   - `tests/plans.rs` checks kept plans against SQLite: after changes here and in SQLite, after
     a schema change in SQLite, after a rolled-back one here, and after ALTER. It fails without
     the run numbers.
   - The research worktree's plan cache had this bug; it was switched off in its tests.

Measured on a quiet machine, each bench pinned to one core (`start /affinity 8`). Ratios are to
SQLite's time; below 1 is faster:

| Query or operation | Before | After |
|---|---|---|
| look up by id, normal locking | 0.6–1.0× | 0.5–0.6× |
| look up by id, exclusive locking | 2× | 0.3× |
| first screen of 50 rows, exclusive | about 1× | 0.3× |
| count(\*) | 2.0× | 0.4–0.5× |
| sum and avg over all | 1.2–1.5× | 1.1–1.2× |
| filter without an index | 1.8× | 1.4–1.5× |
| group by month | 1.1× | 0.9–1.0× |
| sort without an index, top 10 | 1.7× | 1.7–1.8× (change #5 not done yet) |
| count of an index range | 2.6–4× | 2.9–3.1× (change #6 not done yet) |
| insert 100k rows, rollback / WAL | 2.4× / 2.2× | 1.5× / 1.4× |
| update a tenth, rollback / WAL | 2.1× / 3.3× | 1.8× / 2.7× |
| delete a tenth, rollback / WAL | 1.1× / 2.3× | 1.1× / 2.0× |

Next, from docs/speed-research.md:
- #5: sort keys in one buffer.
- #6: text keys compared as bytes.
- #7: leaf edits in place, for updates and deletes.
- #8: the fill rule, which shrinks the file from 7.3 MB to about 6.0 MB.
- #9: UPDATE and DELETE along one cursor.
- Kept plans for INSERT, UPDATE and DELETE too.

## 2026-11-27: speed, three more changes (#5, #6 and #8 of docs/speed-research.md)

- **Sort keys** are worked out into one reused vector. A row that ORDER BY … LIMIT turns away
  no longer costs a new vector.
- **UTF-8 text in keys** is compared as bytes (`Coll::compare_bytes`), as SQLite does, with no
  UTF-8 check on every comparison. Invalid UTF-8 now sorts by its bytes, like SQLite, where it
  used to sort by its lossy text.
- **The fill rule.** A balance adds a page only in an index, and only when the pages would come
  out more than 90% full. Table leaves no longer get the extra page: a row that grew by a byte
  turned three full pages into five at 60%.

Measured pinned to one core, as ratios to SQLite's time:
- sort without an index, top 10: 1.7–1.8× → **1.2–1.3×**
- count of an index range: 2.9–3.1× → 2.6–2.7×
- **file size after bench_write: 7.3 MB → 6.0 MB** (SQLite's is 5.7 MB)
- unchanged within noise: inserts 1.4×, updates 1.8× (WAL 2.8×), deletes 1.0× (WAL 1.9×),
  sum/avg 1.2×, filter 1.4×.
- WAL insert runs on this laptop ranged from 1.4× to 2.4×. Take the minimum of several runs.

Left in the plan, in order:
- **#7, leaf edits in place,** and **#9, UPDATE and DELETE along one cursor,** for updates.
- **Kept plans for INSERT, UPDATE and DELETE.**
- **#10:** fewer allocations when planning.
- **#12:** comparison nodes made for `column op literal`, for the filter.
- **#14:** whole-number REALs stored as integers.
- **The index range count:** it still decodes into Values and goes through the join. A count over
  an index range could count cells the way count(\*) does.

## 2026-11-27: the rest of the speed plan, in one run

Everything left in docs/speed-research.md went in, change by change, with the whole test suite
after each:

- **count(\*) over an index seek counts the entries in range.** No row is filled and no
  aggregate steps. Index walks borrow entries from the page (`Scan::next_payload`). With no
  GROUP BY, the one group is kept outside the map.
- **Comparisons:**
  - A literal compared with a column takes its affinity once, at compile time.
  - A comparison needing no affinity skips converting.
  - WHERE terms of the form `column op literal` are checked on the stored record before a row
    is filled, so a row they turn away costs no decoding. This is not done on a LEFT JOIN's
    right side. `tests/plans.rs` `conditions_checked_on_the_record` covers 22 edge cases
    against SQLite.
- **Planning borrows tables and indexes** from the schema (kept behind `Rc`) instead of copying
  them twice per statement.
- **Inserts:**
  - One row of plain values goes straight into the row.
  - Records and index entries are made inside their cell's bytes (`record::encode_cell`).
  - The new entry is parsed once for the comparisons on the way down (`cmp_unpacked`), as is
    an entry being removed.
  - Changed pages are kept in a hash map and sorted once at commit.
  - A new largest rowid goes down the right edge without a search.
- **Updates and deletes:**
  - A cell goes into a freeblock, or into a page defragmented in place (SQLite's
    allocateSpace), instead of a rebuilt page.
  - Deleting a cell changes the page where it is: `free_space` now changes nothing when it
    fails.
  - UPDATE and DELETE take the row's values from the WHERE scan instead of looking each row up
    again. Under OR REPLACE each row is still looked up, since OR REPLACE may delete rows
    picked later.
- **Whole-number REALs in REAL columns are stored as integers,** in records and in index entries,
  as SQLite does (within 2^51; they read back as REAL). `tests/write.rs`
  `whole_reals_stored_as_integers` checks this.
- **WAL commits write each wal-index block once,** instead of two small writes per frame.

**A bug found on the way, fixed before it was committed.** For a while, index entries made for
removal carried a cell's length prefix (`encode_cell(...).0` instead of the bare record), so
UPDATE and DELETE damaged the index.
- tests/write.rs didn't catch it. tests/concurrency.rs did, every time.
- It was found by building earlier commits in a separate checkout: two passed, and the bug was
  in the uncommitted work.
- `record::encode_fields` now makes bare records with REAL handling.

New tools:
- `examples/sprof.rs`: the research's sampling profiler. It needs dbghelp.dll from the Windows
  SDK beside the exe and `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`. Flags: `--fresh` (new
  SQL text each run), `--insert`, `--sqlite`.
- `examples/time_query.rs`: one query on cached pages, both engines, in exclusive or `--normal`
  locking, with `--fresh` available.
- `examples/wal_update_probe.rs`: a WAL update's statement and its checkpoint, timed apart.

**Note:** `cargo build --release` doesn't rebuild the examples. Build with `--examples` before
measuring, or the old benchmark runs.

### Where it stands (pinned to one core, ratio to SQLite's time; below 1 is faster)

| Query or operation | Start of the day | Now |
|---|---|---|
| look up by id, normal / exclusive locking | 0.6–1.0× / 2× | 0.5× / 0.3× |
| look up by an indexed name, exclusive | 3.4× | 0.5× |
| first screen of 50 rows | 0.4–0.5× | 0.3× |
| count of an index range | 2.6–4× | **1.0×** |
| count(\*) | 2.0× | 0.4× |
| sum and avg over all | 1.2–1.5× | 1.1× |
| filter without an index | 1.8× | **1.0×** |
| group by month | 1.1× | 0.9× |
| sort without an index, top 10 | 1.7–2.0× | 1.2× |
| insert 100k rows (rollback / WAL) | 2.4× / 2.2× | **1.2–1.4× / 1.1–1.4×** |
| update a tenth (rollback / WAL) | 2.1× / 3.3× | 1.3–1.6× / 1.9–2.1× |
| delete a tenth (rollback / WAL) | 1.1× / 2.3× | **0.8–0.9× / 1.2×** |
| file after bench_write | 7.3 MB | 5.9 MB (SQLite 5.7) |

### Still slower, and what is known

- **WAL update in bench_write: about 2×.**
  - examples/wal_update_probe times the same update apart: phai-sql's statement and
    commit take 105–130 ms against SQLite's 128–166, and the checkpoints take about 17–19 ms
    each. So phai-sql is not slower there.
  - In bench_write, SQLite's update takes only 65 ms, right after its big insert transaction.
    The gap is in SQLite's state at that point (likely pages still in its cache), not yet
    understood.
- **SQL text run for the first time: about 2–2.7× SQLite's prepare.** About 95 allocations in
  planning make 66% of it the heap. Kept plans make repeated text 0.8× SQLite's. The fix is
  fewer allocations in the lexer (tokens as slices of the text), the parser and the compiler's
  scope and plan structures.
- **sum/avg (1.1×), sort (1.2×), insert (1.2–1.4×):** the remaining per-row costs are decoding
  into Values, the push pipeline's closures, and the heap.

## 2026-11-27, last: where to pick up (written for whoever continues)

### The rare WAL failure: cause found and fixed
- **The symptom:** the soak test failed once, after 42 seconds, in WAL mode. A phai-sql
  reader saw a sum that wasn't 0, while the row count and the index count agreed. It did not
  come back in about 3 hours of soak time.
- **The cause,** found by an independent review of wal.rs:
  - `checkpoint_locked`'s RESTART or TRUNCATE called `restart_header(h)`, which set
    `self.ident`/`self.hdr` to the restarted header, but `h` was the -shm's newest header.
  - If SQLite had committed after this connection's last read, the next `begin_read` thought
    nothing had changed, kept the stale cache, and a write built on it lost SQLite's change.
- **Fixed:** the header is taken over only if `self.ident == Some(h)`. Otherwise `ident`/`hdr`
  are cleared, so the next read resets.
- **Test:** `tests/wal.rs` `checkpoint_restart_after_another_programs_commit` reproduces it in a
  fixed order and failed before the fix.
- **Still to do: run `examples/soak.rs` for 60 minutes on the new build.** The two 60-minute
  soaks started earlier run an older exe, from before the fix.
- **A second, minor point from the review:** `checkpoint_locked` runs the read-mark loop even
  when nBackfill == mxFrame. SQLite runs it only when nBackfill < mxFrame. The reviewer found
  no wrong read from it; gate it on `backfill < mx` to match.

### Stage 4.5 (encryption): begun
- **Done:**
  - `src/file/crypt.rs`: the SQLCipher 4 page codec.
    - AES-256-CBC with a random IV per write.
    - HMAC-SHA512 over ciphertext + IV + page number (little-endian u32).
    - The key: PBKDF2-HMAC-SHA512, 256,000 iterations, or a raw 32-byte key.
    - The HMAC key: PBKDF2 with 2 iterations over the salt XOR 0x3a.
    - 80 reserved bytes per page; the salt is page 1's first 16 bytes.
    - Keys are zeroized on drop.
  - `Database::create_encrypted` / `open_encrypted` / `open_writable_encrypted` with
    `Key::Password` or `Key::Raw`.
  - The pager decrypts pages read from the file and the WAL, and encrypts dirty pages at commit
    and as WAL frames. The journal keeps encrypted pages (`Pager::original` reads raw). The
    header is read through `Database::file_header`.
  - `tests/encrypt.rs`: round trip, a wrong key, tampering, WAL mode, and no plain text in the
    file or the -wal.
- **Not done, in order:**
  1. **Check against real SQLCipher** (the blueprint's "done when").
     - The machine has DB Browser for SQLite in `C:\Program Files (x86)\DB Browser for SQLite\`,
       with `sqlcipher.dll` (32-bit) and `DB Browser for SQLCipher.exe`. It also has the x86 MSVC
       compiler: `C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvarsall.bat x86`.
     - The plan: a small 32-bit C probe that does `LoadLibraryExA(dll, NULL, 8)`, then
       `sqlite3_open_v2`, `PRAGMA key = '…'` and the SQL from its arguments, printing rows. A Rust
       test builds it with `cmd /C vcvarsall x86 && cl`, or skips when the DLL or compiler is
       missing.
     - Then both directions: SQLCipher-made files read by us, ours read by SQLCipher, plus
       `PRAGMA cipher_integrity_check`.
     - The settings we assume are SQLCipher 4's defaults. Check the DLL's version with
       `PRAGMA cipher_version`. A SQLCipher 3 DLL would use other defaults.
  2. **Key slots** (`shop.phdb-keys`): Argon2id plus AES-256-GCM per slot, a recovery key, DPAPI,
     add/remove/list, and re-key (written to a new file, then swapped). The `aes-gcm` and
     `argon2` crates are already in Cargo.toml (downloaded with the user's permission), so the
     "unused dependency" warnings are expected until then.
  3. **Encrypt / decrypt / change password on an existing file.** The page layout changes
     (reserved bytes), so the file is rewritten whole, like sqlcipher_export: written to a new
     file, then swapped.
  4. **The crash test, encrypted,** and the soak test, encrypted.

### Other open items, by size
- **SQL text run for the first time is 2–2.7× SQLite's prepare.** The cause is allocations in
  the lexer, parser and compiler (`examples/sprof.rs --fresh` shows it). Repeated text and
  parameters are already faster than SQLite.
- **WAL update in bench_write is about 2×,** but `examples/wal_update_probe` timed apart shows
  ours faster. So it is in SQLite's state after the insert transaction; not understood yet.
- **Stage 4 leftovers:**
  - The unix locks are written but have never been run (no Linux here).
  - A read-only -shm is refused.
  - `synchronous = NORMAL` doesn't exist yet.
- **The research worktrees** under `.claude/worktrees/` (`agent-a5b7…`, `agent-a2c6…`) hold the
  speed experiments. Everything useful from them has been ported, so they can be removed with
  `git worktree remove`.

### How to work here
- **Build offline:** `cargo build --offline --release`. The crates are in D:\Tools\Rust\cargo.
  `cargo build --release` does not rebuild the examples: add `--examples` before measuring.
- **Tests:** `cargo test --offline --release`, 74 tests, all passing at the end of the day.
- **The soak test:**
  - Run it with `cargo run --release --example soak -- 60` from a copied exe, so that builds
    don't lock it.
  - Switches: SOAK_MODES, SOAK_DIR, SOAK_CKPT_EVERY, and more.
  - It is the only test that catches races between processes. Run it after any change to
    wal.rs, pager.rs or the B-tree writer.
- **Measuring:** pin to one core (`cmd /c start /affinity 8 /wait /b target\release\examples\bench_db.exe`)
  and take several runs. This laptop varies by 2×.
- **The rules in force:**
  - Commit locally; push only when the owner says so.
  - Never read MySQL/MariaDB GPL code.
  - Cryptography comes from RustCrypto only.
  - Every file written must pass SQLite's integrity_check.
- **Nothing has been pushed today.** All the work is in local commits on `main`.

## 2026-11-27, later still: stage 4.5 checked against SQLCipher, key slots, re-key

- **Checked against SQLCipher 4.6.1 itself:** `tests/sqlcipher.rs`, run through
  `tests/sqlcipher/probe.c`.
  - The probe is a 32-bit C program built for x86 by `tests/sqlcipher/build_probe.bat` into
    `target/sqlcipher/`. It drives DB Browser for SQLite's `sqlcipher.dll`.
  - Checked: our files open in SQLCipher (password and raw key) and pass `cipher_integrity_check`
    and `integrity_check`; SQLCipher's files open here; both write in turn, in rollback and WAL
    mode; a wrong key is refused by both; a re-keyed file opens with the new key only.
  - The tests skip where the DLL or Visual Studio's x86 compiler is missing.
- **Key slots** (`src/keyslots.rs`, `KeySlots`), in `<db>-keys`:
  - Slot kinds: password (Argon2id 64 MB × 3, then AES-256-GCM, with kind and name bound in), the
    recovery key (64 hex digits shown once), and a Windows user (DPAPI).
  - An HMAC-SHA512 over the whole file, keyed from the file key, checked on every unlock.
  - Saved through a temporary file, flushed, then renamed.
  - API: `create`, `load`, `unlock_password`, `unlock_recovery`, `unlock_windows_user`,
    `add_password`, `add_windows_user`, `remove`, `list`, `replace_after_rekey`.
- **`Database::rekey_file(path, old, new)`:**
  1. Copies the WAL in (TRUNCATE).
  2. Needs EXCLUSIVE, so no other connection may be open.
  3. Decrypts and re-encrypts every page with a new salt into `<db>.rekey`, flushed.
  4. Renames that over the file.

  After a re-key the slots start again: `replace_after_rekey` makes the doer's password slot and
  a new recovery key, and everyone else is added again. Their old slots locked the old key, and
  re-locking them would need their passwords.
- **Tests:** `tests/keyslots.rs` (unlock by every kind, add/remove, a wrong file key, a changed
  byte in -keys, re-key) and 4 SQLCipher tests. 81 tests pass in all.

### Still open in stage 4.5
- ~~Encrypt or decrypt an existing file~~: done.
  - `Database::export_to(dest, key)` copies everything into a new file, as sqlcipher_export
    does: tables with their own CREATE statements and their rows with their rowids, then the
    indexes, the views, the AUTOINCREMENT counters, user_version and application_id.
  - `Database::encrypt_file` / `decrypt_file` export into `<db>.convert`, then rename it over the
    file. The WAL is copied in first, and the file must be free.
  - Triggers, WITHOUT ROWID and virtual tables are refused rather than dropped.
  - To make the copy possible, INSERT now takes an explicit `rowid`/`oid`/`_rowid_` in a table
    with no INTEGER PRIMARY KEY, as SQLite does.
  - A password-only file changes its password with `rekey_file(old, Key::Password(new))`.
  - Tests: `tests/encrypt.rs` `encrypt_and_decrypt_an_existing_file`, and the converted file
    opening in SQLCipher (`tests/sqlcipher.rs`). 83 tests pass.
- ~~The crash test, encrypted~~ and ~~the soak test, encrypted~~: done, see below.
- **`last used` in the slots** is not kept (it would mean writing -keys on every unlock).
- **The race in `rekey_file`:** between closing the file and the rename, another program could
  open it. Rename while still holding the file once Windows allows replacing an open file
  (FILE_RENAME_FLAG_POSIX_SEMANTICS), or document it.
- **The two 60-minute soaks on the fixed build** were still running when this was written.
  Their output is in the session's scratchpad (`soak-F1.txt`, `soak-F2.txt`). If they're lost,
  run them again.

## 2026-11-27, last of the day

- **The WAL fix is confirmed.** Two 60-minute soaks on the fixed build both passed, with
  checkpoints 5× as often as usual, in both modes. integrity_check is ok and both sums are 0.
  The build before the fix failed the same soak (a reader saw a sum that wasn't 0, and SQLite's
  reader saw it too, so the file itself was briefly wrong).
- **An outside review of the blueprint** marked it down on scope, on two design holes, and on
  MySQL-over-SQLite differences. The answers are in docs/blueprint.md, "A review of this
  blueprint":
  - Stages 5, 6 and WebAssembly are later work.
  - The masking rule is tightened: a labelled column may only appear bare in the select list.
  - Tables with triggers were already refused. Tables with generated columns are now refused
    too, since their values were written without being computed.
  - A dialect contract is to be written before stage 5.
- 84 tests pass.

## 2026-11-27: the crash test on encrypted files, and two bugs it found

`tests/crash_encrypted.rs` cuts the power at every write, with the cut write torn in half, as
the stage 3 and WAL crash tests do. After each cut, the file has to open with the key it should
have and hold the old rows or the new ones. A plain copy of its pages also has to pass SQLite's
`integrity_check`; `testing::decrypt_copy` makes that copy, page by page.
- **A commit,** in rollback mode, in WAL mode, and in WAL mode with a checkpoint after every
  commit: 47 cuts in each of the first two runs, all recovered.
- **`rekey_file`** on a file whose WAL still holds frames.
- **`encrypt_file` and `decrypt_file`.**
- **The key slots:** a save cut in half, and a re-key of the database and its slots together.

Renames now go through `testing::rename` and count as writes, so a cut can land between two
renames. Slot saves go through `testing::write_new_file`.

**Bug 1, data loss: a checkpoint of a WAL nobody had indexed copied nothing.**
- Such a WAL is one left by a crash, or one copied without its `-shm`.
- `Wal::checkpoint` answered "nothing to copy". TRUNCATE gives (0, 0) when it worked, so
  `rekey_file` and `convert_file` took that as success.
- They then copied the file without the WAL's pages, and the swap threw the WAL away. Every
  change in the WAL was lost.
- Fixed: the checkpoint builds the wal-index first (`Wal::build_index`), as the last close
  already did and as SQLite does. `rekey_file` and `convert_file` also check that the `-wal` is
  really empty before copying.
- Test: `tests/wal.rs` `checkpoint_of_a_wal_nobody_indexed`. It fails without the fix.

**Bug 2: a power cut during a checkpoint of an encrypted file locked the key out.**
- A cut that tore page 1 in the main file made `read_open` fail its HMAC and answer "wrong key".
- The whole page 1 was still in the WAL. Plain files never hit this, because their header bytes
  come first in the page, in the half that reaches the disk.
- Fixed: when page 1 fails its check and a `-wal` with frames lies beside the file, the file is
  opened through the WAL (SQLCipher's 4 KB pages need no header for that), and page 1 is read
  from there. If the WAL doesn't hold page 1 either, it is still a wrong key.

**A design hole, closed: `KeySlots::rekey`.**
- `rekey_file` followed by `replace_after_rekey` is two separate steps. A cut between them left
  the file under a new key that no slot held: everyone was locked out.
- `KeySlots::rekey(db, unlocked, person, password)` now does both, in this order:
  1. makes an empty `<db>.rekey`;
  2. writes `<db>-keys.next`;
  3. re-keys, which renames `.rekey` over the file;
  4. renames `-keys.next` over `-keys`.
- After a cut, `load` finds `-keys.next`. If `.rekey` is still there it throws `-keys.next` away
  (the old key stands); if not, it renames `-keys.next` into place.
- `replace_after_rekey` stays, documented as the unsafe way.

89 tests pass. Clippy has no new warnings. A 10-minute soak on the new build passed in both modes (integrity_check ok, sums 0); the hour-long one wasn't run again.

Still open here:
- ~~The soak test on an encrypted file~~: done (2026-11-28, below).
- **What the crash test doesn't cover:** like the earlier crash tests, it simulates a process
  killed mid-write, not the OS losing writes that were never flushed. Renames are trusted to be
  atomic, and the folder isn't flushed after a rename.

## 2026-11-28: the WAL UPDATE, looked into

bench_write's WAL UPDATE (a tenth of 100,000 rows, the name indexed and grown by a byte) was
about 1.9× SQLite's. What was found, by timing each part (pinned to one core, best of 10, the
statement alone inside BEGIN ... ROLLBACK):
- **SQLite's statement takes 32 ms in WAL mode but 77 ms in rollback mode**: in rollback mode it
  writes original pages to the journal as it goes. phai-sql journals only at commit, so its time
  is the same in both modes. So bench_write's WAL ratio is mostly SQLite being quick there, not
  phai-sql being slow there. The commit and the checkpoint cost the same in both engines.
- **Changed: a page's one freeblock joins the gap in one move** (`insert_in_place`, step 3). A
  row grown by a byte doesn't fit its old place, so 7,055 of the 20,000 cell inserts were
  rewriting the page whole, every cell measured and copied. Now, when the page has one freeblock,
  the cells before it are moved up over it with one `copy_within` and the pointers below it
  shifted, as SQLite's defragmentPage does in that case. Whole rewrites: 552. The statement:
  90 → 76 ms in WAL mode, 95 → 75 ms in rollback mode (now SQLite's 77).
  Test: `tests/write.rs` `rows_growing_a_byte_at_a_time`. It fails when the pointer shift is
  broken on purpose.
- **Changed: a table scan checks the WHERE before filling the whole row** (`exec.rs`, the rowid
  scan; `plain_expr`). Only for WHERE terms made of columns, constants and operators (checked
  again in `each`, so twice for a row that passes), not on the right of a LEFT JOIN, and only
  when the query reads columns the WHERE doesn't. Saves ~2 ms here: 90,000 names not made.
- **What is left, by part, in phai-sql's 76 ms:** the WHERE scan and row values 15-21 ms,
  removing index entries ~20 ms, writing the table rows ~17 ms, adding index entries ~16 ms.
  About 2 µs per B-tree change, against SQLite's ~0.7. No one cause; candidates: `locate`'s
  comparisons (each `cmp_unpacked` parses the cell's record header again), `Pager::page`'s
  RefCell and hash lookups (~15 per row), and allocations per row (the entry, the probe, the
  cell, the row's values).
- **sprof pinned to one core is unreliable:** under it a run takes 3.3 s instead of 76 ms (the
  sampler shares the core; see the second round below: run it unpinned). `sprof - N 2000 --update` was added for it
  anyway (`-`: bench_write's UPDATE).
- bench_write after: WAL update 107-137 ms against SQLite's 60-63 (was 120-124), rollback update
  103-115 against 90-97. Tests: 90 pass. Clippy: no new warnings. A 10-minute soak passed in
  both modes (integrity_check ok, sums 0).

### Second round: allocations and index comparisons

Measured with a counting allocator, the UPDATE made 24 allocations a row (56 MB for 10,000
rows). Changed:
- **`locate`'s path is a fixed array** (`write::Path`, 24 steps; deeper is refused as damaged,
  SQLite's own limit is 20), not a Vec on the heap. `locate` runs three times a row.
- **The old cell is copied only if it has overflow pages** (`overflowing_cell`), to free them;
  before, every replaced row and removed entry was copied just to look.
- **An index cell already made is tried in place as it is**, copied only for `settle`.
- **UPDATE's new row moves the SET values in** and copies only the other columns (the old name
  was cloned and then thrown away).
- **`||` borrows its text sides**: one string made, of the right size, not three.
- **`cmp_unpacked` compares a first text field (UTF-8, BINARY, ascending) straight from the
  cell** when the header size and the first serial type are one byte each; most comparisons on
  the way down an index end there. A tie or any other shape goes the long way. Reversing its
  answer makes 5 tests in `tests/write.rs` fail, so the tests do reach it.

Now 12.5 allocations a row. The UPDATE statement alone (pinned, best of 10): 76 → 60-63 ms,
SQLite 31-33. bench_write: WAL insert 302-327 ms (was 347-361; SQLite 286-322), rollback insert
278-326 (was 321-336), WAL update 96-122 (was 107-137). Reads: unchanged within noise.

Tests: 90 pass. Clippy: one warning fewer. A 10-minute soak passed in both modes
(integrity_check ok, sums 0).

Still slower, in the profile now: the index comparisons (still ~20% with the fast path), heap
(~18%), the WHERE scan's eval. Not done: a last-page cache in `Pager::page` (2.9% in the
profile). `sprof` must not be pinned to one core: its sampling thread then shares the core and
makes the program ~45× slower, which is what made the earlier profile look wrong.

### Third round: tried, nothing kept but the profiler's fixes

- **Tried and taken out again,** each timed pinned, best of 10, against the build before it:
  - index probes kept on the stack (`Unpacked`, up to 8 values) instead of a Vec: two
    allocations fewer a row;
  - a table scan reading a record no further than its last wanted value.

  Neither moved the UPDATE (60-63 ms either way), so neither was kept.
- **Why the heap looked so big:** an allocation costs ~50 ns here, so two fewer a row is
  ~1 ms, below the noise. The heap's share in the profile is spread over the 12.5 allocations
  a row that are left. Making a difference would take removing most of them: the row vectors
  of the WHERE scan, the encoded cells, the entries.
- **No page is read from disk** during bench_write's UPDATE or DELETE (counted). The
  `NtReadFile` in the --update profile comes from its ROLLBACK: `put` takes a changed page out
  of the cache, and the rollback drops the changes, so the next run reads those pages again.
- **sprof fixed:**
  - Its sampler could hang for good. It grew its sample vector while the main thread was
    suspended, which can wait forever on a heap lock that thread holds. The vector is now
    reserved up front. This was also behind the earlier stalls and slow runs.
  - With --update it samples only during the statement, not the BEGIN or the ROLLBACK.
  - Symbols are loaded for every module, so ntdll and vcruntime show by function. Now:
    RtlSizeHeap / RtlFreeHeap ~11%, memcmp ~6%.
- **Where the UPDATE's time goes now,** by the profile: index comparisons (`cmp_at`, `locate`,
  `cmp_unpacked`, memcmp) ~25%, the heap ~11%, the WHERE scan's eval and fill ~10%,
  `Pager::page` ~4%. None is one change away from a big gain. The next real step would be
  structural:
  - the UPDATE read the B-tree once for the WHERE and walked it again per row (3 `locate`s);
  - SQLite updates through the cursor it is already on.

## 2026-11-28: the soak test on encrypted files

`SOAK_ENCRYPTED=1 soak.exe 10` (examples/soak.rs) runs the soak on SQLCipher-encrypted files,
enc-rollback.db and enc-wal.db, with a raw key.
- **Who works on each file.** SQLite can't open them, so it is two phai-sql writers and two
  phai-sql readers, each on its own connection. SQLCipher 4.6.1 is a third writer and a reader,
  through tests/sqlcipher's x86 probe, one process per transaction.
- **SQLCipher only if it is there.** It joins when DB Browser's DLL and
  `target/sqlcipher/probe.exe` exist. `cargo test --test sqlcipher` builds the probe.
- **At the end:**
  - the WAL is copied in (TRUNCATE);
  - SQLCipher's `cipher_integrity_check` must give nothing;
  - a decrypted copy (`testing::decrypt_copy`) must pass SQLite's `integrity_check` with the
    sum 0.
- **10 minutes, passed in both modes:**

  | Mode | Commits (phai-sql, phai-sql, SQLCipher) | Rows |
  |---|---|---|
  | WAL | 24,070, 25,325, 948 | 13,415 |
  | rollback | 19,320, 16,300, 34 | 9,573 |

  Both files: cipher_integrity_check ok, integrity_check ok, sum 0.
- **Few SQLCipher commits in rollback mode,** because it waits for the lock while the two
  phai-sql writers keep retrying. It still writes and reads there, so the mix is tested.

## 2026-11-28: foreign keys

Written from sqlite.org/foreignkeys.html, in `src/sql/fkey.rs`, enforced while
`PRAGMA foreign_keys` is on (off by default, and changed only outside a transaction, as in
SQLite).
- **Read from CREATE TABLE** (`schema.rs`): `REFERENCES` on a column and `FOREIGN KEY (...)
  REFERENCES` as a table constraint, with ON DELETE / ON UPDATE (NO ACTION, RESTRICT, SET NULL,
  SET DEFAULT, CASCADE), MATCH, and [NOT] DEFERRABLE [INITIALLY DEFERRED | IMMEDIATE]. They are
  in `Table::foreign_keys`. `Table::primary_key` is new too (the PK's columns in order).
  - A column's `REFERENCES ... ON DELETE SET DEFAULT` used to be taken for the column's own
    DEFAULT. It is read whole now.
- **How violations are counted** (the module comment has it in full):
  - A child with no parent adds one; a parent removed with children adds one per child; a
    change that mends one takes one off.
  - Immediate keys count per statement (`Database::fk_statement`), checked when it ends.
    Deferred ones count per transaction (`fk_deferred`), checked at COMMIT; a failed COMMIT
    leaves the transaction open.
  - Checks run before the row is written. Actions run after it, as statements of their own
    (recursion up to 1000 deep), so a cascade into a cascade is counted like anything else.
  - RESTRICT fails at once.
  - Every statement keeps its undo record while foreign keys are on.
- **The parent key** must be the PRIMARY KEY, a UNIQUE constraint or a UNIQUE index (any order
  of its columns). Otherwise: `foreign key mismatch - "child" referencing "parent"`. A missing
  parent table gives `no such table: main.parent`.
- **Comparing keys:** the parent column's affinity and collation. Lookups are SQL, so an index
  on the child's columns is used.
- **DROP TABLE of a parent** first deletes its rows (actions run, violations count; a mismatch
  is ignored), as SQLite does.
- **PRAGMA foreign_key_list(t)** and **foreign_key_check[(t)]**: SQLite's columns, keys
  numbered from the last one written.
- **Tests:** `tests/foreign_keys.rs`, 8 tests against SQLite. Each statement must succeed on
  both or fail on both with the same message, and the files must end the same, ours passing
  integrity_check. They cover:
  - a child without its parent;
  - every action, on delete and on update;
  - deferred keys and COMMIT;
  - a tree that refers to itself, with cascades;
  - composite keys, mismatches and a missing parent table;
  - DROP TABLE;
  - the pragma off, on, and inside a transaction;
  - 600 random statements, checked every 50.

  With enforcement switched off on purpose, all 8 fail.
- **Not done:**
  - `PRAGMA defer_foreign_keys`.
  - Violations already in the file when foreign keys were turned on aren't counted: mending
    one doesn't take it off.
  - Speed: each row checked runs a planned SELECT (not kept between rows), and the keys are
    worked out again for every row.
- 98 tests pass. Clippy: nothing new in the library.

## 2026-11-28: SAVEPOINT, RELEASE, ROLLBACK TO

From sqlite.org/lang_savepoint.html.
- **Each savepoint keeps a copy of the transaction's dirty page map** (`Pager::snapshot`), with
  the deferred foreign key count. The pages are shared through `Rc`, so the copy is cheap, and a
  page changed later is copied before it changes.
- **ROLLBACK TO** puts the map back (`Pager::restore`). A page changed only since then had
  already left the cache, so it is read from the file again. Then the schema is read again.
- **The rules followed:**
  - Outside a transaction, SAVEPOINT starts one, and RELEASE of its outermost savepoint
    commits. Inside BEGIN it never does.
  - RELEASE also drops the newer savepoints. ROLLBACK TO keeps the savepoint and drops the newer
    ones.
  - Names ignore case; a repeated name means the newest.
  - COMMIT and ROLLBACK end all of them. "no such savepoint: x" as SQLite says it.
- **Tests:** `tests/savepoint.rs`, 4 tests against SQLite, through `tests/common` (the
  side-by-side helper, shared from now on). They cover:
  - nested savepoints;
  - the transaction a savepoint starts;
  - repeated names;
  - schema changes and 4,096 rows rolled back;
  - deferred foreign keys rolled back with a savepoint.
- 102 tests pass. A 10-minute soak on this build passed (pager.rs changed).

## 2026-11-28: upsert and RETURNING

From sqlite.org/lang_upsert.html and lang_returning.html.

**Upsert** (`INSERT ... ON CONFLICT [(columns)] DO NOTHING | DO UPDATE SET ... [WHERE ...]`,
several clauses allowed):
- **Which constraint:** the first one the row would break, checked in SQLite's order (the
  rowid, then each UNIQUE index). The first clause whose target is that constraint's columns,
  or that has no target, takes it.
- **DO NOTHING** skips the row. **DO UPDATE** is an UPDATE of the row in the way, through the
  usual UPDATE, so constraints, foreign keys and RETURNING apply. In it, `excluded.x` is the
  value the row would have had, and the table's own name or the INSERT's `AS` alias means the
  row in the way.
- **Everything else as usual:** a conflict no clause covers is handled by the statement's
  conflict mode. NOT NULL and CHECK aren't upsert's.
- **A target that is no PRIMARY KEY or UNIQUE constraint** gives SQLite's error.
- **Not done:** `ON CONFLICT (...) WHERE` (partial indexes aren't written yet, so it is
  refused).

**RETURNING** on INSERT, UPDATE and DELETE:
- **How:** the text after RETURNING becomes a SELECT over one row, with the table's columns as
  parameters, plus rowid / oid / _rowid_ when no column has the name. It runs on each row the
  statement changes: the new values, or the old ones for DELETE. An upsert's update counts; a
  row deleted by REPLACE or by a foreign key action doesn't, as in SQLite.
- **Where the rows come out:** `Database::query` runs the statement and hands out the rows;
  `execute` changes the same and drops them.
- **Not done:** a RETURNING that matches no row gives no column names (SQLite gives them).

**Also:** RETURNING is a reserved word now (not taken as a table alias).

**Tests:** `tests/upsert_returning.rs`, 3 tests against SQLite. 105 tests pass.

## 2026-11-28: ALTER TABLE RENAME TO, RENAME COLUMN, DROP COLUMN

`src/sql/alter.rs`, from sqlite.org/lang_altertable.html. The CREATE statements in
sqlite_schema are rewritten token by token, and the tests check that the text comes out as
SQLite's own.
- **RENAME TO.** The new name goes in double quotes, as SQLite writes it:
  - in the table's own statement, and its self-references;
  - in its indexes' `ON`, and SQLite's `sqlite_autoindex_<table>_N`;
  - in other tables' `REFERENCES`;
  - in views, where the name follows FROM, JOIN or a FROM comma, or comes before a `.`;
  - in `sqlite_sequence`.
- **RENAME COLUMN.** The new name is written bare where the old token was bare and the new name
  was given bare; otherwise it goes in quotes (SQLite's rule). It changes:
  - the column's definition, and inside parentheses (CHECK, GENERATED, table constraints);
  - this table's indexes;
  - `REFERENCES this(cols)` in any table;
  - views reading the table, except names after AS.

  A column's type is never touched.
- **DROP COLUMN.** It is refused, with SQLite's messages, when the column is:
  - the PRIMARY KEY, UNIQUE, or the last column;
  - indexed, or named in a table-level FOREIGN KEY;
  - named in a CHECK or generated value of another column, or in a view reading the table.

  A column's own REFERENCES goes away with it, as in SQLite. Otherwise its definition is cut
  from the CREATE TABLE and every row is written again without the value. Rows written before
  an ADD COLUMN are read with their defaults.
- **Not done:**
  - Tables with triggers are refused (the triggers would need rewriting).
  - Views are rewritten by these token rules, not by a full parse as SQLite does them.
- **Tests:** `tests/alter.rs`, 3 tests against SQLite, checking the rows and sqlite_schema's
  text. `tests/common` now drops rusqlite's " in <sql> at offset N" from SQLite's messages, and
  has `same_by_sqlite` for what phai-sql can't query itself (sqlite_schema). 108 tests pass.

## 2026-11-28: VACUUM, VACUUM INTO, and the header pragmas

From sqlite.org/lang_vacuum.html.
- **How VACUUM works.** The database is copied, packed, into one in memory with the same page
  size and reserved bytes (`export_into`, split out of `export_to`). The copy's pages are then
  written over the file as one ordinary transaction: journaled in rollback mode, into the WAL
  in WAL mode. That is how SQLite copies its vacuumed file back, so other connections keep
  working.
- **The header** stays the file's, but for:
  - the size, and the freelist (none);
  - the schema cookie, one up as in SQLite;
  - the schema format, if the copy's is newer (format 4 stores 0 and 1 as types 8 and 9).
- **Shrinking, crash-safe.** `Database::commit` now puts the pages past the new end into the
  journal too, as SQLite's backup does. Before, a power cut after the cut could not have
  brought them back. `Pager::set_page_count` drops the cut pages from the cache.
- **VACUUM INTO 'file'** writes the packed copy to a new file in rollback mode and leaves this
  one alone. "output file already exists" if the file has bytes.
- **Refused, with the reason:**
  - inside a transaction, or while this connection is reading, with SQLite's messages;
  - encrypted files (rekey_file packs them), UTF-16 files, auto-vacuum files.
- **New pragmas:**
  - `user_version` and `application_id`: read and set, as signed 32-bit numbers, inside the
    transaction open or in a write of their own;
  - `page_count`, `freelist_count`, `page_size`, `schema_version`: read only.
- **Tests:** `tests/vacuum.rs`, 3 tests:
  - packing, compared with SQLite: within 5% of its page count, no free pages, the rows, the
    view, sqlite_sequence and user_version kept;
  - WAL mode and VACUUM INTO;
  - a power cut at every write of a VACUUM that shrinks the file. Each time, the file opens with
    all its rows and passes integrity_check, recovered by phai-sql or SQLite in turn.
- 111 tests pass. A 10-minute soak on this build passed.

## 2026-11-28: CREATE TABLE ... AS, UPDATE ... FROM, OR FAIL / OR ROLLBACK

- **CREATE TABLE name AS SELECT.** The CREATE TABLE text is written as SQLite's
  createTableStmt writes it, and the tests check it against SQLite's:
  - each column typed by the result's affinity (`SelPlan::result_columns`): INT, TEXT, NUM,
    REAL, or none;
  - names quoted when they need it (`ident_put`, with SQLite's keyword list now in
    `lexer::is_keyword`);
  - repeated names made `x:1`, `x:2`;
  - one line, or one column a line when the names add up to 50 or more.

  Then the rows are inserted.
- **UPDATE ... FROM.** The FROM tables are joined onto the WHERE scan, and each row of the table
  is updated once, by its first match (SQLite leaves which one open). `pick` now qualifies the
  rowid with the table's name, since another table has one too.
- **OR FAIL** keeps what the statement did before the row that broke a UNIQUE, NOT NULL or CHECK
  constraint (committed, outside a transaction). **OR ROLLBACK** undoes the whole transaction.
  A foreign key violation still undoes just the statement, as in SQLite.
- **Not done: TEMP tables.** They need a second, temporary database with its own names (the
  `temp.` schema). They are refused with the reason.
- **Tests:** `tests/more_dml.rs`, 3 tests against SQLite. 114 tests pass.

## 2026-11-28: WITH RECURSIVE

From sqlite.org/lang_with.html (`exec.rs`: `RecPlan`, `Compiler::recursive_cte`,
`Runner::recursive`).
- **What counts as the initial part:** the compound's parts before the first that reads the
  CTE.
- **How it runs:** the initial rows go into a queue. Each row taken off it is a row of the
  result, and each recursive part then runs with the CTE's name standing for that one row
  (`Src::Queue`). The rows they make join the queue, and with UNION only rows not seen before
  (by the columns' collations).
- **LIMIT and OFFSET:** the CTE's LIMIT ends it; OFFSET skips rows of the result but still lets
  them recurse, as in SQLite.
- **Errors:** a CTE whose first part reads itself is "circular reference: name".
- **Not done:** ORDER BY in a recursive CTE (SQLite's queue in order), refused with the reason.
- **Tests:** `tests/recursive.rs`, 2 tests against SQLite:
  - series, LIMIT / OFFSET, factorials, Fibonacci, strings, dates;
  - a recursive CTE beside a plain one, and used twice;
  - an org chart both ways;
  - a graph with a cycle, and two recursive parts;
  - inside INSERT and UPDATE ... IN.
- 116 tests pass.

## 2026-11-28: RIGHT and FULL OUTER JOIN

`exec.rs`: `CorePlan::right`, `Runner::join_all`, `Level::seen` / `skip`.
- **The main loops:** a RIGHT JOIN's right side runs as an inner join, a FULL JOIN's as a LEFT
  JOIN. Each right-side row that matches its ON is marked: by rowid, or by its place in a
  subquery's rows.
- **Then, for each RIGHT or FULL JOIN in turn:** its source is scanned whole and the marked rows
  are left out. The rest come out with everything to their left NULL, and the joins after it
  run on them.
- **Which conditions apply where:**
  - The unmatched rows are checked against the WHERE of every level up to the join, not its
    ON (they matched nothing).
  - A WHERE condition on tables to the left of a RIGHT or FULL JOIN moves to that join's level.
    Matches are decided by ON alone; WHERE comes after the NULL rows are made. Before this move,
    `a RIGHT JOIN b ... WHERE a.id IS NULL` gave b's matched rows twice.
- **Not done:** RIGHT / FULL JOIN with USING. The column shown is the left one, which is NULL
  in an unmatched row.
- **Tests:** `tests/joins.rs`, 2 tests against SQLite. They cover:
  - WHERE on either side, `IS NULL`, and extra ON terms;
  - count, coalesce and LIMIT;
  - a subquery on the right;
  - three tables, mixing RIGHT, FULL, inner and LEFT joins.
- 118 tests pass.

## 2026-11-28: row values

From sqlite.org/rowvalue.html. `(a, b, ...)` parses as `Expr::Row`, and the parser rewrites
what uses it into comparisons of the parts (`compare_rows`, `is_rows`, `row_in_select`,
`row_parts` in parser.rs):
- **Comparisons:**
  - `=` is all parts equal, `<>` is any part different;
  - `<` `<=` `>` `>=` are decided by the first parts that differ:
    `a1 < b1 OR (a1 = b1 AND (...))`;
  - `IS` / `IS NOT` work part by part.

  The NULLs come out as SQLite's: unknown until a part decides it.
- **IN:**
  - `IN ((1, 2), (3, 4))` is any of those rows equal;
  - `IN (SELECT x, y ...)` is EXISTS over the subquery, its columns named `_rv0`, `_rv1` ...
- **Row subqueries:** `(SELECT x, y ...)` on one side becomes one scalar subquery per column.
- **UPDATE ... SET (a, b) = (x, y)**, or `= (SELECT ...)`, sets each column. A wrong count gives
  "2 columns assigned 3 values".
- **A row value left anywhere else** is "row value misused", as in SQLite.
- **Not done:**
  - A row value is worked out once per part it is compared by (an expression in it may run
    twice).
  - `(a, b) IN (SELECT ...)` gives false where SQLite gives NULL (no match, but a NULL in the
    subquery).
  - `SELECT *` inside a row subquery.
- **Tests:** `tests/row_values.rs`, 2 tests against SQLite:
  - all 648 comparisons of two-part rows made from 1, 2 and NULL;
  - three-part rows;
  - WHERE with rows, IN lists and IN subqueries, row subqueries;
  - UPDATE SET of rows, and the errors.
- 120 tests pass.

## 2026-11-28: the JSON functions

`src/sql/json.rs`, from sqlite.org/json1.html, checked against SQLite 3.46.
- **Done:**
  - json, json_valid, json_type, json_extract (one path or several), `->` and `->>`;
  - json_array, json_object, json_array_length, json_quote;
  - json_set / json_insert / json_replace / json_remove, json_patch (RFC 7396);
  - the aggregates json_group_array and json_group_object.
- **As SQLite keeps JSON:**
  - as text, its strings and numbers as written: `json()` minifies but keeps `2.50` and
    `A`;
  - paths `$`, `.key`, `."key"`, `[N]`, `[#-N]`, `[#]`;
  - `x -> 'key'` and `x -> 2` mean `$.key` and `$[2]`; a negative number is "bad JSON path";
  - json_set and json_insert make the objects and arrays a path needs;
  - errors "malformed JSON" and "bad JSON path: '...'".
- **The JSON subtype.** In SQLite a value one JSON function hands straight to another goes in as
  JSON, not as a string: `json_array(json('[1]'))` is `[[1]]`, `json_array('[1]')` is
  `["[1]"]`. phai-sql's values have no subtype. Instead the compiler wraps such arguments in
  `json_sub` (`exec::json_arg`), which marks the text with a leading NUL for the function
  taking it. Which functions make JSON and which take it: `json::makes_json` / `takes_json`.
- **Not done:**
  - JSON5 input (SQLite reads it in json(); json_valid without flags refuses it here too);
  - JSONB, json_error_position, json_pretty (json_each / json_tree: done, below);
  - a NULL label in json_group_object is left out (SQLite fails).
- **Tests:** `tests/json.rs`, 4 tests against SQLite: reading, making, changing, and JSON in a
  table (WHERE on `->>`, the aggregates, an UPDATE with json_set).

## 2026-11-28: partial indexes and indexes on expressions, written

Tables with them could only be read before; now they can be written too (`dml.rs`: `Computed`,
`index_parts`, `computed_index`, `ix_key`).
- **How an entry is made.** Such an index is read from its CREATE INDEX: each term's text,
  COLLATE and DESC, and its WHERE. A SELECT of the terms (and the WHERE) is made over the row,
  with the row's values as parameters named as the table's columns. `ix_key` runs it for each
  row written or removed. A partial index whose WHERE doesn't take the row gets no entry.
- **One way for every use.** Adding and removing entries, the UNIQUE checks (INSERT, UPDATE,
  REPLACE, upsert, CREATE UNIQUE INDEX over rows already there) all go through `ix_key`. A
  partial UNIQUE index only checks the rows it holds.
- **Collations:** a term's COLLATE, else a plain column's own, else BINARY. REAL columns store
  whole numbers as integers in these indexes too.
- **Errors as SQLite's:**
  - "UNIQUE constraint failed: t.col" for plain columns, "index 'name'" for an index on
    expressions;
  - an unknown function or column in the terms fails at CREATE INDEX.
- **Reading:** the planner still uses neither kind (it doesn't prove a WHERE implies a partial
  index's). Queries are right, just not sped up by them.
- **Speed:** each row written runs a planned SELECT per such index (not kept between rows).
- **Tests:** `tests/indexes.rs`, 2 tests against SQLite. integrity_check checks every index's
  entries against the table. They cover:
  - partial indexes, UNIQUE among one customer's open orders;
  - UPDATE moving rows in and out, and REPLACE;
  - CREATE INDEX over rows already there;
  - indexes on lower(), substr() and arithmetic, NOCASE, a partial one on an expression;
  - their errors.
- 125 tests pass (23 binaries).

## 2026-11-28: DELETE without WHERE, emptied at once

SQLite's truncate optimization: `DELETE FROM t` with no WHERE and no RETURNING empties the table
and each of its indexes with `Tree::clear`. That frees every page but the root, which becomes an
empty leaf, and the count of rows is the change count, as in SQLite. With foreign keys on and the
table in one, rows still go one by one, so the actions and counts happen.
Test: `tests/more_dml.rs` `delete_without_where`. It checks the count and the file against
SQLite, and a power cut at every write, after which the file holds every row or none and passes
integrity_check.

## 2026-11-28: 'localtime' and 'utc'

`datetime.rs`: `utc_offset`, `to_local`.
- **The time zone.** The offset comes from the computer's time zone: on Windows through
  SystemTimeToTzSpecificLocalTime (windows-sys, the `Win32_System_Time` feature, already in the
  downloaded crate), on unix through localtime_r's tm_gmtoff.
- **As SQLite does it:**
  - 'localtime' moves a year outside 1970 to 2037 into that range to look it up, then back;
  - 'utc' is found by up to four guesses, each put right by how far its local time misses;
  - either modifier twice does nothing the second time, and a time from 'now' is UTC already.
- **Tests:** `tests/more_dml.rs` `localtime_and_utc`, against SQLite on this computer (the same
  zone for both). The years tried: 1066, 1900, 1970, 2000-02-29, 2026, 2038, 2100.
- **Not checked:** daylight saving. This computer's zone (Asia/Bangkok) has none, so the
  DST-edge dates in the test change nothing. Windows uses the zone's rules of now for every
  year (the C library SQLite uses on Windows does too).

## 2026-11-28: BETWEEN and rowid IN (...) seek

`exec.rs` `Compiler::access`, `Access::RowidIn`.
- **BETWEEN:** `col BETWEEN lo AND hi` (not NOT BETWEEN) gives two range terms, `>= lo` and
  `<= hi`, so an index or the rowid range seeks with it. Its condition is never marked as
  enforced: a seek that uses one end only still checks the whole BETWEEN.
- **rowid IN:** `rowid IN (list)`, or the INTEGER PRIMARY KEY column, looks up each value,
  sorted and without repeats (values made integers as `rowid = x` makes them). The condition
  stays checked as well.
- **On the 1M-row bench file:**
  - `id IN (4 values)` takes 2.1 ms (SQLite 0.8);
  - `name BETWEEN ...` counting 13,880 rows takes 11.8 ms (SQLite 1.8).

  A full scan was about 70 ms. SQLite counts from the index alone; phai-sql reads each row.
- **Not done:** IN on an index column (one seek per value).
- **Tests:** `tests/more_dml.rs` `between_and_rowid_in`, against SQLite. It covers affinities,
  NOCASE, a DESC index, NULL ends, NOT BETWEEN, an empty range, duplicates and text in IN, a
  join, and a subquery.
- The 10-minute soak on the DELETE-without-WHERE build passed.

## 2026-11-28: json_each and json_tree, and table-valued functions in FROM

- **In FROM:** `name(args)` parses as `Source::Func` and compiles to `Src::Tvf`. Its arguments
  are compiled with the sources before it in scope. Its rows are made each time its level is
  reached, from the arguments worked out on the row so far. So
  `FROM doc, json_each(doc.body, '$.tags')` reads each doc's own body; it is a lateral join.
  The planner counts the arguments as columns read; before, `doc.body` wasn't decoded and the
  join was empty.
- **The columns:** SQLite's key, value, type, atom, id, parent, fullkey and path, plus json and
  root, which are hidden (not in `*`).
  - **json_each:** the elements of the array or object at the path, or the value itself when it
    is neither.
  - **json_tree:** that value and everything under it, depth first.
- **fullkey** writes `.key` for a plain name and `."key"` otherwise, as SQLite does.
  `json_each()` with no argument gives no rows, as in SQLite.
- **id and parent:** they number the rows here. SQLite's are offsets into its binary JSON, so
  they differ, and the tests leave them out.
- **Tests:** `tests/json.rs` `json_each_and_json_tree`, against SQLite. It covers:
  - arrays, objects, scalars, empty arrays, paths, a missing path;
  - each doc's tags, EXISTS, GROUP BY, and LEFT JOIN json_tree.
- All 24 test binaries pass.

## 2026-11-28: writing WITHOUT ROWID tables

From sqlite.org/withoutrowid.html. `dml.rs`, the end of the file: `Wr`, `wr_*`, `cmp_prefix`.
- **The table** is a B-tree of the index kind. Each row is a record of its values in storage
  order, the PRIMARY KEY's columns first (`Table::storage`). Rows are found and ordered by those
  columns with their collations and DESC (`Table::pk_desc` is new).
- **The table's other indexes** end each entry with the primary key's columns they don't
  already hold, in place of a rowid (`Ix::tail`), as SQLite keeps them. integrity_check checks
  them.
- **What works:**
  - INSERT, with OR IGNORE / OR REPLACE on the key or a UNIQUE index;
  - CHECK and NOT NULL, and the key's columns NOT NULL, as SQLite requires in these tables;
  - UPDATE, the key too, as the row out and the row in;
  - DELETE, and DELETE without WHERE emptied at once;
  - RETURNING;
  - CREATE [UNIQUE] INDEX over rows already there;
  - VACUUM and encrypting or decrypting a file, which copy these tables now
    (`export_into` inserts them without a rowid).
- **Refused, with the reason:**
  - foreign keys on such a table, upsert, UPDATE ... FROM;
  - indexes on expressions and partial indexes on such a table;
  - DROP COLUMN on such a table.
- **Tests:** `tests/without_rowid.rs`, against SQLite, including integrity_check. It covers:
  - Thai keys, a two-column key with NOCASE and DESC, UNIQUE, the key's errors;
  - REPLACE, 64× growth by INSERT ... SELECT, rows with overflow pages;
  - UPDATE of the key, RETURNING, DELETE;
  - CREATE UNIQUE INDEX, VACUUM, DELETE without WHERE.

  `tests/common` reads such tables in the order of all their columns (they have no rowid).
- All 24 test binaries pass.

## 2026-11-28: TEMP tables, views and indexes

- **Where they live.** Each connection has a temporary database (`Database::temp_db`), made in
  memory on first use with the file's page size and reserved bytes, so pages hold the same
  there. Its tables are marked `Table::temp`. It is never written to the file.
- **Finding tables.** Lookups (`table_rc`, `cached_table`, `cached_index`, `cached_views`)
  look in the temporary database first, as SQLite does: a TEMP table hides the file's table of
  that name, and `temp.x` / `main.x` parse.
- **Reading.** Each scan reads the pages of the database its table is in
  (`Database::pager_for(t.temp)`), and so does the planner's choice of index
  (`schema_for(t.temp)`). One query can mix TEMP and file tables: joins, `INSERT INTO temp ...
  SELECT FROM file`, `CREATE TEMP TABLE ... AS`.
- **Writing.** `W::change` works out whether the statement's table is TEMP (or the CREATE says
  TEMP) and sets `W::temp` while it runs. Every page, schema row and sqlite_sequence then is the
  temporary database's (`W::pager`, `own_schema`, `own_table`).
- **Transactions.** COMMIT and ROLLBACK take the temporary database with them, and so do a
  statement's undo record and SAVEPOINT / ROLLBACK TO. A failed CREATE TEMP made inside a
  statement that also first made the temporary database isn't undone; that is the one hole.
- **Not done:** foreign keys between TEMP and file tables (SQLite doesn't allow them either);
  TEMP triggers.
- **Tests:** `tests/temp_tables.rs`, against SQLite. It covers:
  - a TEMP table with an index, joined with the file's;
  - INSERT / UPDATE / DELETE, and a TEMP table hiding a file table;
  - CREATE TEMP TABLE AS, a TEMP view, AUTOINCREMENT in TEMP;
  - ROLLBACK and SAVEPOINT over both databases, DROP of each.

  At the end SQLite reads phai-sql's file, which holds the file's tables only.
- All 25 test binaries pass.

## 2026-11-28: writing auto-vacuum files

`src/file/autovac.rs`, from fileformat2.html ("Pointer Map") and the auto_vacuum pragmas.
Auto-vacuum files could only be read before; now they can be written.
- **The pointer map** is worked out again at each commit (`map`). The walk covers the B-tree
  pages from sqlite_schema and every root, their overflow chains, and the freelist. The
  pointer-map pages are written from it (`write_ptrmap`, only those that change). The B-tree
  code tracks none of it, so a missed update can't hide there. It costs a walk of the file per
  commit; making that incremental is for later.
- **New pages** skip the pointer-map pages, as they skip the lock page (`Pager::append`).
- **FULL mode** packs at each commit (`pack`). The last page moves into the lowest free page,
  and the one pointer to it is fixed: the parent's child or right pointer, the cell's overflow
  pointer, or the previous overflow page's. When the last page is free it is cut off, and so
  are trailing pointer-map and lock pages. The freelist is then written again.
- **INCREMENTAL mode** packs on `PRAGMA incremental_vacuum[(N)]`, at most N pages.
- **Roots stay together, as SQLite keeps them:**
  - a new table's or index's root goes just after the last root (`alloc_root`), moving what was
    there;
  - DROP moves the last root into the place freed and tells sqlite_schema (`drop_root`,
    `W::roots_freed`), highest root first;
  - the header's largest root is then the largest root there is, which SQLite's
    integrity_check checks.
- **PRAGMA auto_vacuum:** read gives 0 / 1 / 2. Setting it works on a file with no table yet,
  as SQLite allows without VACUUM.
- **Also fixed:** DROP TABLE of a TEMP table looked for its indexes in the file's schema (they
  weren't freed).
- **Not done:** VACUUM of an auto-vacuum file is still refused.
- **Tests:** `tests/auto_vacuum.rs`, 4 tests. integrity_check checks every pointer-map entry.
  They cover:
  - FULL mode, 1 KB pages: no free page after DELETE, the file smaller, UPDATE to bigger rows,
    CREATE / DROP of tables and indexes. Then SQLite itself writes on, auto-vacuuming, and
    integrity_check is still ok.
  - INCREMENTAL mode: incremental_vacuum(5) gives back exactly 5 pages, then all.
  - A new file made auto-vacuum by phai-sql.
  - A power cut at every write of a packing commit: the rows before or after, integrity_check
    ok.
- 26 test binaries pass. A 10-minute soak on this build passed.

## 2026-11-28, end of the day: speed against SQLite after all of today's work

`bench_db` (1M rows) and `bench_write` (100,000 rows), pinned to one core, 3 runs each. Each
figure below is the best of the 3, in ms, SQLite then phai-sql. The raw output is in
`docs/bench-2026-11-28.txt`.

| Reading, 1M rows | normal locking | exclusive locking |
|---|---|---|
| look up by id | 0.08 / 0.04 | 0.01 / 0.00 |
| look up by indexed name | 0.08 / 0.04 | 0.01 / 0.00 |
| names in an index range | 0.51 / 0.50 | 0.43 / 0.45 |
| first screen of 50 | 0.15 / 0.06 | 0.09 / 0.03 |
| jump to the middle | 0.16 / 0.06 | 0.09 / 0.03 |
| count(\*) | 20.4 / 8.1 | 20.3 / 8.8 |
| sum and avg over all | 93.2 / 99.6 | 90.7 / 99.5 |
| filter without an index | 84.9 / 66.4 | 83.0 / 72.1 |
| group by month | 724 / 619 | 711 / 612 |
| sort without an index, top 10 | 89.7 / 112.3 | 93.1 / 120.3 |

| Writing, 100,000 rows | rollback journal | WAL |
|---|---|---|
| insert all, one transaction | 243 / 308 (1.27×) | 268 / 328 (1.22×) |
| update a tenth | 90 / 104 (1.16×) | 63 / 102 (1.62×) |
| delete a tenth | 84 / 71 (0.85×) | 50 / 69 (1.38×) |
| file size | 5.7 / 5.9 MB | 5.7 / 5.9 MB |

- **Reading:** lookups, first screens and count are 2-3× faster than SQLite; scans, filters
  and grouping are about the same or faster. sum/avg are about 1.1× SQLite's time, a sort with
  no index about 1.2-1.3×.
- **Writing:** 1.16-1.27× SQLite in rollback mode; in WAL mode 1.2-1.6×; a delete in rollback
  mode is faster than SQLite's.
- **Against this morning (before today's speed work):**
  - insert in rollback mode 321-336 → 308-313;
  - insert in WAL mode 347-361 → 328-339;
  - WAL update 120-124 → 102-116;
  - reads unchanged.

  Today's features (foreign keys off by default, TEMP, auto-vacuum, partial indexes and so on)
  cost nothing measurable where they aren't used.
- **Left, as found earlier:** the WAL UPDATE (SQLite's statement is quick in WAL mode, phai-sql's
  per-row B-tree work about 2× SQLite's), sum/avg and sort (per-row decoding into Values).

## 2026-11-28: sqlite_schema readable, and the pragmas tools use

- **SELECT from sqlite_schema / sqlite_master** (and sqlite_temp_schema / sqlite_temp_master)
  works: it is an ordinary table at page 1 with SQLite's five columns, so WHERE, joins, rowid
  and ORDER BY all work (`Compiler::named_source`).
- **`src/sql/pragma.rs`:**
  - **table_info / table_xinfo.** A column's type and DEFAULT are cut from the CREATE TABLE's
    text with the lexer, as SQLite keeps them: `decimal(10, 2)`, `'none'`, `-1`, `1 + 2` for
    `DEFAULT (1 + 2)`, `CURRENT_TIMESTAMP`. Generated columns are hidden from table_info. A
    WITHOUT ROWID table's key is NOT NULL.
  - **index_list.** Newest first; origin c / u / pk; partial. A WITHOUT ROWID table's key is
    listed as its `sqlite_autoindex_<t>_N`.
  - **index_info / index_xinfo.** xinfo adds the rowid, or the WITHOUT ROWID key, with DESC and
    collations. Expression terms are cid -2.
  - **table_list, database_list, encoding.**
- **`pragma_xxx(args)` in FROM**, with or without arguments, and with SQLite's hidden `arg` and
  `schema` columns. The argument may read the tables before it:
  `FROM sqlite_master m JOIN pragma_table_info(m.name)`.
- **Not done:**
  - integrity_check / quick_check of phai-sql's own (SQLite's is used to check);
  - a view's column types in table_info (given empty);
  - the WITHOUT ROWID key index's number when UNIQUE constraints come before the key;
  - cache_size, synchronous, and the other pragmas that set behaviour.
- **Tests:** `tests/introspection.rs`, against SQLite. 27 test binaries pass.

## 2026-11-28: math functions

sqlite.org/lang_mathfunc.html, in `func.rs` (`is_math`, `math`):
- **The functions:** acos, acosh, asin, asinh, atan, atan2, atanh, ceil / ceiling, cos, cosh,
  degrees, exp, floor, ln, log(X) (base 10) and log(B, X), log10, log2, mod, pi, pow / power,
  radians, sin, sinh, sqrt, tan, tanh, trunc.
- **As the page defines them:**
  - an argument is taken with numeric affinity: `'9'` is 9, `'abc'` gives NULL, NULL gives
    NULL;
  - outside the domain the result is NULL (sqrt(-1), ln(0), acos(2), mod(x, 0));
  - ceil / floor / trunc keep an integer an integer.
- **Not checked against SQLite.** The SQLite builds here (rusqlite's bundled one, DB Browser's
  SQLCipher) are built without SQLITE_ENABLE_MATH_FUNCTIONS, so `tests/more_dml.rs`
  `math_functions` checks the page's definitions instead: exact values, NULLs, types, arity
  errors.

## 2026-11-28: generated columns, read and written

From sqlite.org/gencol.html. Before, a table with a VIRTUAL generated column couldn't be read,
and a table with either kind couldn't be written.
- **Each generated column's expression** is cut from the CREATE TABLE's text
  (`schema::generated_texts`, `Column::generated_expr`).
- **Reading:** a VIRTUAL column is compiled against its own table's columns
  (`Compiler::virtual_columns`, `Level::gen`). It is worked out in `fill` once the stored values
  are in, with the column's affinity. A table with such columns is decoded whole (its `wanted`
  stays all), and the WHERE-first partial decode is off for it. `Database::rows()` works them
  out too (`dml::generated_values`).
- **Writing:** INSERT and UPDATE work every generated value out from the row (a SELECT over the
  row's values, one pass per generated column so one may read another), then CHECK and the
  indexes run on them. STORED values go into the record, VIRTUAL ones don't (`Table::storage`
  leaves them out). The old row read for an UPDATE or DELETE has its values worked out too, so
  indexes on generated columns stay right. WITHOUT ROWID tables do the same.
- **As in SQLite:**
  - `cannot INSERT into generated column "x"`, `cannot UPDATE generated column "x"`;
  - INSERT without a column list takes values for the other columns only.
- **Tests:** `tests/more_dml.rs` `generated_columns`, against SQLite. It covers STORED and
  VIRTUAL, a VIRTUAL one reading a STORED one, indexes on both, CHECK on one, UPDATE, DELETE,
  the errors, and table_xinfo. `tests/write.rs` and `tests/differential.rs` now expect these
  tables to be written and read instead of refused. 27 test binaries pass.

## 2026-11-28: window functions

From sqlite.org/windowfunctions.html. Before, OVER, FILTER and WINDOW were refused.
- **Parsing:** `func(...) [FILTER (WHERE ...)] OVER (name | spec)` is parsed into `Expr::Window`.
  - A spec is `[base] [PARTITION BY] [ORDER BY] [frame]`.
  - A frame is ROWS, RANGE or GROUPS, with BETWEEN, UNBOUNDED / N PRECEDING / CURRENT ROW / N
    FOLLOWING, and EXCLUDE.
  - The WINDOW clause's named windows are put in place while parsing (`window::resolve_named`),
    in the result columns, HAVING and that SELECT's ORDER BY, with SQLite's rules for building
    one on another.
  - FILTER on a plain aggregate becomes `agg(CASE WHEN cond THEN x END)`.
- **Running:** `window::rewrite`, at the start of `Compiler::select`, splits the SELECT in three:
  - **inner SELECT:** FROM, WHERE, GROUP BY, HAVING. Its columns are every part without a window
    (`_win_c<k>`), and each window's arguments, keys and FILTER.
  - **window stage:** `Source::Window`, run as `Src::Win`. It materializes the inner rows and
    adds each window's value (`window::compute`: a sort per window by partition and order keys,
    peer groups, frames).
  - **outer SELECT:** the result, DISTINCT, ORDER BY, LIMIT.
  - The helper columns are hidden, so `*` beside a window shows the table's columns only.
- **Functions:** row_number, rank, dense_rank, percent_rank, cume_dist, ntile, lag, lead,
  first_value, last_value, nth_value, and every aggregate as a window, including over frames and
  with FILTER. A frame running from UNBOUNDED PRECEDING keeps its aggregate as the frame grows.
  Other frames are summed over again for each row: O(rows × frame).
- **Errors, as SQLite gives them:**
  - `misuse of window function f()`
  - `no such window: w`
  - `DISTINCT is not supported for window functions`
  - `RANGE with offset PRECEDING/FOLLOWING requires one ORDER BY expression`
  - `unsupported frame specification`
  - `cannot override PARTITION clause of window: w`
  - the argument checks of ntile and nth_value
- **Not yet:**
  - windows inside a compound SELECT's parts (refused, Unsupported);
  - `t.*` beside a window;
  - the window's ORDER BY collation (BINARY is used).
- **Tests:** `tests/window.rs`, against SQLite: 5 tests covering ranking, value functions,
  frames of every kind with EXCLUDE, FILTER, named windows, GROUP BY with windows, views,
  subqueries, ORDER BY/LIMIT/DISTINCT, the errors and column names. 28 test binaries pass.

## 2026-11-28: triggers

From sqlite.org/lang_createtrigger.html. Before, CREATE TRIGGER was refused, and a table with a
trigger (made by SQLite) couldn't be written.
- **What it covers:**
  - BEFORE, AFTER and INSTEAD OF;
  - INSERT, DELETE, UPDATE [OF columns];
  - FOR EACH ROW and WHEN;
  - bodies of INSERT, UPDATE, DELETE and SELECT;
  - RAISE(IGNORE | ABORT | FAIL | ROLLBACK, msg);
  - TEMP triggers.
- **Kept as SQLite keeps it:** "CREATE TRIGGER " plus the text from the name to END, in
  sqlite_schema with rootpage 0 (`Schema::triggers` now holds the text too).
  - A trigger on a TEMP table is TEMP.
  - DROP TABLE and DROP VIEW take their triggers with them.
  - VACUUM / export make the triggers last, so the rows copied don't fire them.
- **Running** (`sql/trigger.rs`):
  - `parser::trigger_def` cuts the body and WHEN into text and NEW.x / OLD.x references (`Piece`).
  - When a row changes, each reference becomes a parameter (`?1..?n` NEW, `?n+1` its rowid,
    then OLD's). So each statement is parsed and planned once, like any other.
  - Statements run through `W::change` one level deeper, as the foreign key actions do.
  - The parsed definitions are kept in `memo`, which is cleared when the schema changes.
- **Hooks in dml.rs:**
  - `insert_values`: BEFORE, then AFTER once the row and its index entries are in.
  - `delete`: the row read again before BEFORE and before the delete, since an earlier row's
    trigger may have changed or deleted it. The page-by-page DELETE without WHERE is off while a
    DELETE trigger exists.
  - `update`: BEFORE, then the row's other columns read again, then AFTER.
  - INSERT/UPDATE/DELETE on a view runs its INSTEAD OF triggers (`view_change`), or fails with
    "cannot modify v because it is a view".
- **As SQLite does:**
  - triggers run newest first, the temporary database's before the file's;
  - a trigger doesn't fire again while it runs (recursive_triggers off);
  - BEFORE INSERT sees values with their affinities and rowid -1 when none is given yet;
  - `RAISE(IGNORE)` leaves the row alone, and no later trigger runs on it;
  - `RAISE(ABORT, m)` fails the statement;
  - `RAISE(FAIL, m)` keeps the statement's earlier rows (as OR FAIL does);
  - `RAISE(ROLLBACK, m)` undoes the transaction;
  - RAISE outside a trigger fails with "RAISE() may only be used within a trigger-program".
  - The errors match SQLite's: trigger already exists, no such table, INSTEAD OF on a table,
    BEFORE/AFTER on a view, system table, an empty body, a body statement of the wrong kind.
- **Not yet:**
  - triggers on WITHOUT ROWID tables (refused, Unsupported);
  - UPDATE triggers when an upsert's DO UPDATE runs;
  - DELETE triggers for rows that OR REPLACE removes (SQLite fires them only with
    recursive_triggers on, which isn't done either);
  - UPDATE ... FROM on a view;
  - ALTER TABLE on a table with triggers (still refused).
- **Tests:**
  - `tests/trigger.rs`: 7 tests against SQLite, covering each timing and event, UPDATE OF,
    WHEN, order, triggers that change other tables and their own, chains of triggers, RAISE of
    every kind, INSTEAD OF on views, CREATE/DROP errors, TEMP, VACUUM and RETURNING.
  - `tests/write.rs`: the old refusal test now checks that SQLite's trigger runs.
  - 29 test binaries pass.

## 2026-11-28: PRAGMA integrity_check and quick_check, our own

From sqlite.org/pragma.html#pragma_integrity_check, worded as SQLite words it. Before, these
pragmas were refused, and only SQLite (in the tests) could check a file.
- **B-tree half** (`file/check.rs`), as btree.c's checks go:
  - every tree is walked from its root, the right-most child first and then the cells last to
    first, as SQLite does (this sets which cell a message names);
  - rowids out of order, children at different depths, cells off the page;
  - overflow chains and the freelist are walked to their end and told if their length is wrong
    ("overflow list length is X but should be Y", "Freelist: size is X but should be Y");
  - every byte of a page used once, and the fragment count in the page header;
  - every page of the file used ("Page N: never used"), apart from the pointer-map pages and
    the lock-byte page;
  - a bad reference is told in the words of the cell that points to it ("2nd reference to
    page N", "invalid page number N").
  - The messages come as one row starting "*** in database main ***", one line each.
- **Table half** (`sql/integrity.rs`):
  - "wrong # of entries in index i" for every index that isn't partial, for all tables first;
  - then, row by row: "NULL value in t.c", "CHECK constraint failed in t", and (integrity_check
    only) "row N missing from index i". Index entries are matched by value, so a whole REAL
    kept as an integer matches.
  - A tree the B-tree half found wrong isn't read here.
  - "ok" when nothing is wrong.
- **Arguments:** integrity_check(N) stops at N messages. integrity_check(t) checks only t and its
  indexes, with no look at unused pages.
- **Not yet:**
  - the TEMP database;
  - WITHOUT ROWID tables' index contents (their counts are checked);
  - STRICT types;
  - "non-unique entry";
  - the pointer map's entries.
  - Where SQLite's own check fails ("database disk image is malformed", e.g. a table page with
    an index page's type), ours gives its messages instead.
- **Tests:** `tests/integrity.rs`, against SQLite.
  - Sound files are "ok": indexes of every kind, WITHOUT ROWID, overflow, auto-vacuum FULL and
    INCREMENTAL.
  - Damaged on purpose, with the same messages: an index on the wrong column, NOT NULL and CHECK
    added by writable_schema, swapped cells, a wrong fragment count, a short freelist, a cut
    overflow chain, an extra page, two tables on one root, an index short of entries.
  - 30 test binaries pass.

## 2026-11-28: journal_mode TRUNCATE, PERSIST, MEMORY, OFF

From sqlite.org/pragma.html#pragma_journal_mode. Before, only DELETE and WAL were done; the
others were refused.
- `Database::jmode` (`JournalMode`) holds the mode, per connection, as in SQLite. The commit's
  last step, where the transaction counts as done, is the only part that differs:
  - **DELETE:** deletes the journal.
  - **TRUNCATE:** cuts it to 0 bytes and flushes it.
  - **PERSIST:** zeroes its first 28 bytes (no longer hot) and flushes it.
  - **MEMORY / OFF:** writes no journal at all. The originals stay in memory, so ROLLBACK still
    works, but a crash mid-commit can damage the file, as in SQLite.
- **As SQLite does:**
  - Leaving PERSIST or TRUNCATE for a mode that keeps no journal deletes the journal left
    beside the file.
  - Inside a transaction the mode doesn't change (WAL either), and the pragma answers with the
    one in use.
  - A mode it doesn't know is ignored.
  - Before, inside a transaction, switching to WAL failed; it now answers like SQLite.
- **Tests:** `tests/journal_modes.rs`.
  - Each mode against SQLite: what is left beside the file, ROLLBACK, COMMIT.
  - Switching between modes, including WAL and inside a transaction.
  - Files SQLite left in PERSIST/TRUNCATE mode read and written here, and the other way round.
  - A power cut at each write of a TRUNCATE and a PERSIST commit leaves the file as it was
    before or after, rolled back by either side.
  - `tests/wal.rs` now expects SQLite's answers for these modes.

## 2026-11-28: sqllogictest passes in full

The owner allowed the download. sqlite.org's fossil server answers programs with a "you are a
robot" check, so the corpus came from the GitHub mirror `gregrahn/sqllogictest`. That is 116 MB,
1.1 GB unpacked, data files only. It is kept outside the repo, in
`D:\Project.Rust\sqllogictest-dl`.
- **`examples/slt.rs` runs it.**
  - Each file runs on a fresh in-memory database, on all cores.
  - `skipif sqlite` / `onlyif <other>` records are skipped, as SQLite's own runner does.
  - Values are printed as the runner prints them for I, R and T columns, and results are
    compared directly or by MD5 (RustCrypto's `md-5`, a dev-dependency).
  - R values are printed with at most 16 significant digits, as the C library that made the
    answers did.
  - A query that errors where the file expects no rows passes. That is what SQLite's runner
    gave for sum() overflowing.
  - Run with: `cargo run --release --example slt -- <folder or files> [--fails N] [--log path]`
- **The result:**
  - 622 of 622 files clean: 5,729,093 queries and 210,786 statements, 0 wrong.
  - 1,466,249 records are for other engines only.
  - The whole corpus takes about 3 minutes on 22 threads.
- **What it found, each fixed:**
  - **`f(ALL x)`:** the same as f(x); not parsed before. This was most of the first run's
    134,330 failures.
  - **Joins in parentheses:** `FROM (a CROSS JOIN b)`. A group at the start of FROM is spliced
    in whatever its joins are (joins go left to right). A later group is spliced in only when it
    and the join before it are all inner.
  - **`REINDEX [index | table | collation]`:** each index made again from its table's rows.
    WITHOUT ROWID tables' indexes are left as they are.
  - **Join order** (`sql/joinorder.rs`): select5 has 13- to 64-table joins written in a scattered
    order, and our nested loops ran them as cross products. An inner-only join now takes the
    tables in FROM's order, except that a table tied by no condition to those already taken
    waits for one that is.
    - FROM's order is kept wherever it already works: two tables, chains written in order, and
      any SELECT with `*` or `t.*`.
    - select5 went from not finishing to 0.5 s, and select4 from 90 s to 25 s.
- The blueprint's "done when" for stages 2 and 3 named sqllogictest. It now passes.

## 2026-11-28: cargo-fuzz, and what it found

The owner allowed the download: the nightly toolchain and `cargo-fuzz` 0.13.2.
- **Targets** in `fuzz/`:
  - `file`: any bytes as a database file. It is read, checked (integrity_check), and written to
    (DELETE, CREATE TABLE, INSERT).
  - `sql`: any text as SQL, on a small database with tables, an index, a view and a WITHOUT
    ROWID table.
  - Seeds are in `fuzz/corpus/` (small test files; statements from sqllogictest). New finds go
    to `fuzz/corpus-run/` and findings to `fuzz/artifacts/`; both are ignored by git.
- **On Windows:**
  - Only the address-sanitizer build links. `-s none` misses `__start___sancov_cntrs`.
  - The ASan DLL must be on PATH, from
    `C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64`.
  - Run with: `cargo +nightly fuzz run --release file fuzz/corpus-run/file fuzz/corpus/file -- -max_total_time=600 -timeout=10 -rss_limit_mb=2048`
- **Found and fixed, all on damaged files:**
  1. `file/write.rs` panicked reading a freelist trunk whose leaf count runs past its page. Page
     reads there now give a corruption error (`be32` returns Result; `cell32` is kept for cells
     already read whole), and a freelist trunk claiming more leaves than fit is refused.
  2. `file/autovac.rs` indexed pages without bounds. Its reads now give errors too.
  3. A header whose largest root page is past the file's end made autovac's `alloc_root` grow
     the file to reach it (18 s, then out of memory). It is now refused as damaged.
  4. A header page count past the file's end (2.68 billion pages in 635 bytes) made
     integrity_check allocate 2.6 GB. In rollback mode such a file is now refused as damaged, as
     SQLite refuses it. In WAL mode the WAL's own count is used. A hot journal is rolled back
     before this check, so a crash mid-commit still recovers.
- **After the fixes:** 10 minutes of `file` (58,677 inputs) and 10 minutes of `sql` (20,733
  inputs), no finding.
- **To do:** fuzz for hours rather than minutes, and add a target for the WAL and the journal.

## 2026-11-28: the referee is SQLite 3.54.1 now

The owner allowed the upgrade. The tests now use `rusqlite 0.43.0` / `libsqlite3-sys 0.40.0`, which
bundle SQLite 3.54.1 (2026-10-16, the newest release); before, it was 3.46.0.
- **The test code:** one change, `column_names()` is now an iterator.
- **What 3.54 does differently, now done as it does:**
  - **A REAL as text** is `%!.17g`. SQLite works out 18 (sometimes 19) digits with its own
    128-bit arithmetic, rounds them to 17, or to fewer when those give the number back.
    `sql/fpconv.rs` ports its sqlite3Fp2Convert10 and power-of-ten tables (public domain).
    `convert::sqlite_digits` does the rest of its sqlite3FpDecode. The exponent form is used
    below 1e-4 and from 1e17.
    - `tests/real_text.rs` compares 200,000 random doubles with SQLite. One run with
      1,000,000 matched all of them.
    - Before the port, about 0.5% differed in the last digit, then 0.055%.
  - **`concat_ws`** leaves out NULLs only; an empty string is a part.
  - **`json -> -N`** counts from the end, as `$[#-N]`.
- **Results:** all 32 test binaries pass against 3.54.1, and sqllogictest still passes in full.
- **docs/facts.md:** the facts and numbers for the website (phai-sql.monrak.net), each with its
  source and its limits.
- **The write benchmark, made fair** (`bench_write --only sqlite|ours`,
  `--sqlite-cache-mb N`). At 10M rows in one transaction:
  - phai-sql: 75 s, 1,383 MB peak RAM;
  - SQLite with an 8 MB cache: 227 s, 15 MB;
  - SQLite with a 1,400 MB cache: 42 s, 677 MB.
  - phai-sql holds every page a transaction changes in memory until COMMIT, while SQLite
    spills to the file. **Next for writing:** spill dirty pages (and `PRAGMA cache_size`), then
    the 100M-row run of stage 3's "done when".

## 2026-11-28, end of the day: where the whole project stands

A summary for whoever picks this up next. Each section above has the details. The last commit
is 1cc2a6c, pushed to GitHub `main`, and there are no uncommitted changes.

### Stages of docs/blueprint.md

| Stage | State | Still open |
|---|---|---|
| 1 Reading any SQLite file | Done | nothing |
| 2 SQL that reads | Features done; sqllogictest passes in full; fuzzed | fuzz for hours (minutes so far); Studio browsing a .phdb (outside this repo) |
| 3 Writing, rollback journal | Features done; crash tests pass | **a transaction holds every page it changes in memory until COMMIT**, so the 100M-row run within the memory budget doesn't pass yet: needs spilling |
| 4 WAL, more than one user | Done on Windows | unix locks are written but have never been run |
| 4.5 Encryption | Done | nothing |
| Data safety for AI agents (stages 2-3 in the blueprint) | **Not started** | safe mode, `_phai_audit`, `_phai_columns` labels and masking, per-connection row/time/memory limits, `backup_to` |
| 5 MySQL server, 6 phpMyAdmin | Set aside, as the owner asked | not started |

### Correctness, against SQLite 3.54.1 (the newest release)

- All 32 test binaries pass: the 31 test files run against SQLite, plus the unit tests.
- sqllogictest: 622 of 622 files, 5,729,093 queries and 210,786 statements, 0 wrong.
- Soak (10 minutes, phai-sql and SQLite on one file, rollback and WAL) and the crash tests
  pass.

### Speed at 10 million rows (docs/facts.md has the tables, machine and caveats)

- **Reading:** about as fast as SQLite. Lookups through an index and count(*) take about half
  the time, partly because plans are kept; full scans are within ±0.2.
- **Writing:** with the same memory, SQLite is about 1.6 to 1.8 times faster and peaks at half
  the RAM: 42 s and 677 MB against 75 s and 1,383 MB for 10M inserts in one transaction. The
  "3 times faster" seen with equal caches comes only from holding the transaction in memory.
  Don't publish it.

### Done today, 2026-11-28 (the sections above)

- **SQL features:** sqlite_schema and the introspection pragmas; math functions; generated
  columns; window functions; triggers.
- **Checking:** PRAGMA integrity_check / quick_check of our own.
- **Storage:** journal_mode TRUNCATE / PERSIST / MEMORY / OFF.
- **Test tools:** sqllogictest with its runner; join reordering, `f(ALL x)`, joins in
  parentheses and REINDEX, all found by it; cargo-fuzz, whose 4 findings on damaged files are
  fixed.
- **Referee and docs:** the referee moved to SQLite 3.54.1, with its REAL-to-text conversion
  ported; a fair write benchmark; `docs/facts.md` for the website phai-sql.monrak.net.

### Rough share done (judgment, not measurement)

- Core, stages 1 to 4.5: about 90%.
- SQLite behaviour that ordinary programs use: about 90%. All of SQLite: about 70 to 75%. Still
  missing: ATTACH, EXPLAIN QUERY PLAN, ANALYZE, virtual tables (FTS5, R-Tree), triggers on
  WITHOUT ROWID tables, ALTER TABLE on a table with triggers, windows in compound SELECTs,
  VACUUM of auto-vacuum / UTF-16 / encrypted files.
- The whole blueprint: about 45%. Most of what is missing is the AI data safety and stages 5-6.

### Next, in this order

1. **Spilling and `PRAGMA cache_size`.** Changed pages are written out (to the journal and the
   file, as SQLite does) when the cache is full, so a transaction's memory stays bounded. Then
   the 100M-row run of stage 3. This changes the pager, so the soak and the crash tests must
   run again.
2. **Data safety for AI agents.** The blueprint's "AI agents and private data" table. SQLite
   has none of it, so it is phai-sql's own selling point.
3. **Hardening.** Review the 13 `unsafe` blocks (storage.rs, keyslots.rs, datetime.rs); fuzz
   for hours; add a fuzz target for the WAL and the journal.

### Things to know

- **sqllogictest's corpus** is in `D:\Project.Rust\sqllogictest-dl`, outside the repo. Run it
  with `cargo run --release --example slt -- D:\Project.Rust\sqllogictest-dl\src\sqllogictest-master\test`.
- **Fuzzing** needs the nightly toolchain and the MSVC ASan DLL on PATH (see "cargo-fuzz, and
  what it found"). The seed corpus isn't in git (`fuzz/.gitignore`); it is made from the test
  files and sqllogictest.
- **`examples/ask.rs`** asks one query of the bundled SQLite and of phai-sql side by side, the
  quickest way to see a difference.
- The owner's rules still hold:
  - commit locally, and push only when asked;
  - never read MySQL/MariaDB (GPL) code;
  - cryptography from RustCrypto only;
  - every file written must pass integrity_check;
  - run the 10-minute soak after changes to wal.rs, pager.rs or the B-tree writer;
  - ask before downloading.

## 2026-11-28, night: spilling, and PRAGMA cache_size

Done because the owner asked for it ("ทำให้หมดเลย"): item 1 of "Next, in this order".

**What was wrong.** A write transaction kept every page it changed in memory until COMMIT, so
loading 10M rows in one transaction took 1.4 GB, and 100M rows could not be done within the
memory budget at all.

**What it does now, as SQLite's pager does** (src/file/pager.rs, the top of the file):
- When a transaction has changed more pages than the cache holds (`PRAGMA cache_size`, 2,000
  pages by default), all of them are **spilled**: written out of memory before the commit. It is
  checked on every page asked for, so a transaction that only appends spills too.
- **Rollback journal** (DELETE, TRUNCATE, PERSIST): the originals of the pages that existed
  before the transaction go into the journal and are flushed, then the pages are written into the
  database file (not flushed; the commit flushes). The connection takes EXCLUSIVE for that and
  keeps it, as SQLite does. While other programs are reading (EXCLUSIVE can't be had), the pages
  stay in memory and the spill is tried again later, as SQLite's pager leaves them when the file
  is busy. The journal grows in parts (`journal::Writer`): the first part is written as before
  (header and records together, one flush); each later part appends its records, flushes, then
  raises the header's record count and flushes again, so a cut before the count is raised leaves
  only records for pages not yet written.
- **COMMIT** after spills journals only the pages not journaled yet, then writes the rest; a
  **ROLLBACK** plays the journal back into the file (as a hot journal's playback would) and cuts
  the file to its old size.
- **WAL:** the pages are appended to the -wal as frames with no commit mark (`Wal::spill`).
  Readers and recovery never take frames past the last commit frame, and this connection reads
  its pages from them. The commit appends the rest, marks the last, flushes once and indexes all
  of them in the -shm. A rollback forgets them; the next writer writes over them.
- **SAVEPOINTs and a statement inside BEGIN** still go back exactly: before a page is spilled,
  each savepoint or statement that would need it back as the file held it gets a copy in a
  **sub-journal** (SQLite's statement journal: a temporary file, encrypted when the database is,
  deleted when the transaction ends). `ROLLBACK TO` and a failed statement read them back from
  there.
- A statement outside BEGIN keeps no undo record any more (a failure rolls the whole transaction
  back anyway), so a big INSERT ... SELECT copies nothing into the sub-journal.
- With the journal in memory or off (MEMORY, OFF), and for a database that isn't a file, pages
  stay in memory, as before.

**PRAGMA cache_size**, as SQLite: reads back what was set (`-2000` by default, SQLite's default),
`N` pages or `-N` KiB. A file whose header suggests a cache size (the old `default_cache_size`)
gets it. What differs, said here: phai-sql's own default cache is still 2,000 pages (8 MB with
4 KB pages) while it reports -2000 (SQLite's 2,000 KiB); setting `-2000` gives about 500 pages, as
in SQLite. The cache keeps at least 32 pages, and a transaction spills at more than 10 pages at
the least.

**Found on the way:** the first tests used `generate_series`, which neither engine has here, and
passed because both failed with the same message. They use recursive CTEs now, and each one
checks that a spill really happened (`phai_sql::testing::spills()`). The first version checked
for a spill only when a page not yet changed was read, so inserting into a table with no index
(touching only pages already changed) never spilled; it is checked on every page now.

Tests: `tests/spill.rs` (against SQLite, with the same small cache: commit, rollback, ROLLBACK TO
two savepoints, a statement failing on its last row after spilling, a table only appended to, a
reader in the way, encrypted files in both modes, and a power cut at every write while spilling
in both modes); `tests/crash_encrypted.rs` got two rounds with a cache of 10 pages.

The soak (10 minutes, rollback and WAL) passed twice: as it was, and with `SOAK_CACHE=10` (a new
switch: phai-sql's writers get a cache of 10 pages). Whether the soak's transactions are big
enough to spill with 10 pages wasn't measured; the spill tests above are what show spilling
itself.

## 2026-11-28, night: UPDATE and DELETE of millions of rows, out of memory

**Found by the 10M-row write benchmark after spilling:** the insert transaction now peaks at
about 30 MB (it was 1,383 MB), but the whole run still reached 392 MB. The cause was not the
pages: an UPDATE or DELETE picks all its rows before changing any (so a change can't move a row
into the scan's way), and kept them all in a Vec - at 10M rows, a tenth is a million rows with
their values.

**Now** (`sql::spill::RowList`): the picked rows are kept in order up to `temp_memory` (64 MB by
default), and past it in a temporary file, read back in the same order. SQLite keeps them in an
ephemeral table on disk the same way. For an encrypted database they stay in memory, since the
temporary file isn't encrypted (the spilling sorter has that gap too: its runs are plain files,
noted since stage 2).

Measured (`bench_write --only ours`, DELETE mode, default cache of 2,000 pages, this machine):

| rows | insert | update 1/10 | delete 1/10 | peak after the insert | peak overall |
|---:|---:|---:|---:|---:|---:|
| 3M, before | 71.2 s | 11.9 s | 10.1 s | 31 MB | 146 MB |
| 3M, after | 68.9 s | 11.6 s | 9.4 s | 30 MB | 93 MB |
| 10M, spilling, before this fix | 302.9 s | 51.6 s | 36.0 s | (not printed) | 392 MB |

For comparison, facts.md's SQLite 3.54.1 with the same 8 MB cache: 227.2 s, 38.1 s, 26.1 s,
15 MB. So with the same cache phai-sql writes about 1.3 times slower than SQLite, and its peak is
the cache, plus temp_memory when an UPDATE or DELETE picks many rows, plus about 20 MB. That
fits the blueprint's budget for sorts (temp_memory + cache + 32 MB), but it is far above SQLite's
15 MB; lowering `temp_memory` lowers it.

`bench_write` now prints the peak after the insert too.

## 2026-11-28, night: stage 5 started - phai-dbserver speaks MySQL's protocol

The owner lifted the hold on stage 5 ("ถ้าคิดว่าพร้อมก็ทำเลย", then "ทำให้หมดเลย"). Before it, as
the blueprint asks, **docs/dialect.md** was written: the dialect contract, 25 rows, each MySQL 8.0
behaviour with a proposed decision (emulate / refuse / SQLite's way, documented). **Every row is
a proposal for the owner to confirm**; five questions for the owner are at its end.

**What there is** (`src/server/`, `src/bin/phai-dbserver.rs`), written from the protocol's
documentation, never from MySQL's code:
- `phai-dbserver <folder>` serves the folder's `.phdb` files, one database each (`USE shop` opens
  `shop.phdb`). `phai-dbserver <folder> --set-password <user>` adds a user (the password from
  PHAI_PASSWORD or stdin) to `_users.phdb`. Listens on 127.0.0.1:3306 unless `--listen` says
  otherwise, and warns when that isn't this computer.
- **Login:** the handshake v10 and `caching_sha2_password`'s fast path. A client asking for
  another method (mysql_native_password) is switched to it. `_users.phdb` keeps
  SHA-256(SHA-256(password)), which is not a password (logging in needs SHA-256(password)) but is
  a fast hash: a stolen `_users.phdb` can be tried against common passwords quickly. MySQL keeps
  a slow salted hash on disk and needs TLS (or RSA) for the first login of each user; that comes
  with TLS. A wrong password, or an unknown user, costs a second.
- **Commands:** COM_QUERY (text results, several statements with CLIENT_MULTI_STATEMENTS),
  COM_STMT_PREPARE / EXECUTE / CLOSE / RESET / SEND_LONG_DATA (binary results; parameters of
  every type MySQL sends), COM_INIT_DB, COM_PING, COM_QUIT, COM_RESET_CONNECTION,
  COM_SET_OPTION, COM_FIELD_LIST, COM_STATISTICS. Rows are streamed: a SELECT's are sent as the
  engine makes them.
- **The session's own statements:** SET (NAMES, autocommit, time_zone, sql_mode and the
  variables drivers set; SET GLOBAL refused; user variables `@x` refused), USE, SHOW (DATABASES,
  [FULL] TABLES, [FULL] COLUMNS, CREATE TABLE, INDEX, VARIABLES, STATUS, WARNINGS, ENGINES,
  CHARSET, COLLATION, GRANTS, PROCESSLIST), DESCRIBE, `SELECT @@variable`, CREATE DATABASE (a new
  file, in WAL mode). DROP DATABASE is refused for now.
- **MySQL's SQL rewritten** (`server/mysql.rs`, per the contract): both quote kinds are strings
  with backslash escapes, backticks are names, `#` and `/*! */` comments, `||` refused,
  CONCAT / LENGTH / NOW / CURDATE / LOCATE / GROUP_CONCAT ... SEPARATOR, START TRANSACTION,
  INSERT IGNORE, ON DUPLICATE KEY UPDATE with VALUES(), TRUNCATE, and CREATE TABLE in MySQL's
  form (AUTO_INCREMENT, ENUM as a CHECK, KEY / INDEX / UNIQUE KEY inside it made into CREATE
  INDEX, ENGINE=InnoDB only, utf8 character sets only, collations and COMMENTs dropped, ON UPDATE
  CURRENT_TIMESTAMP refused).
- **Errors** carry MySQL's numbers and SQLSTATEs for the common ones (1062, 1146, 1054, 1048,
  1452, 3819, 1050, 1064, 1205, 1235 for what isn't supported, 1105 otherwise).
- autocommit = 0 works as MySQL's: each statement opens a transaction that COMMIT ends.
- Result column types come from the column's affinity, else from the first row's value. A
  prepared statement's result whose column holds values of different types (SQLite allows it)
  can't be sent in the binary protocol: it is refused with the column's name, never converted.

**Checked with real clients on this computer** (`tests/server.rs`): MySQL 8.0's `mysql` command
and PHP 8.2's mysqli and PDO (both emulated and server-side prepares), from `D:\DesktopServer`
(PHAI_MYSQL / PHAI_PHP to point elsewhere; a client that isn't there is skipped with a note).
They log in (a wrong password is refused with 1045), create a database and a table in MySQL's
form, insert (Thai text, blobs with zero bytes, NULLs, doubles), update, delete, read through
plain and prepared statements, get MySQL's error numbers, roll back with autocommit off and with
PDO's transactions; then SQLite checks the file (integrity_check, the rows). Found by hand: Thai
typed in `mysql -e "..."` on the Windows command line arrives as `?` - mysql.exe converts its
arguments to the console's code page; from a file or a program it arrives whole.

**Not done yet (so stage 5 isn't done):**
- TLS (blueprint: by SChannel), and with it the slow hash on disk and the full authentication.
- The contract rows still marked "ยัง" in docs/dialect.md: VARCHAR length, dates, `/` between
  integers, INT ranges, loose GROUP BY, UPDATE's affected rows counting changed rows. Until they
  are done, those differ from MySQL without a word: the server is a preview.
- HeidiSQL, DBeaver and phai-data's `wire.rs` haven't been tried (not on this computer).
- information_schema (stage 6).

Unit tests in each server file (the protocol's numbers, the password check, the rewrites, the
LIKE of SHOW, database names that can't leave the folder).

## 2026-11-28, night: MySQL's strict mode in the server, and CHECK names as SQLite gives them

**docs/dialect.md rows 1, 3, 4, 6, 17 done:**
- A CREATE TABLE through the server puts MySQL's strict mode for each column's type into the
  table as named CHECK constraints: `phai_len_<col>` (VARCHAR/CHAR/BINARY(n), TEXT and BLOB's
  64 KB), `phai_int_<col>` (an integer, in the type's range, UNSIGNED too), `phai_date_<col>`
  (DATE / DATETIME / TIMESTAMP / TIME that are valid, in MySQL's full form), and the ENUM's
  `phai_enum_<col>`. Their names give MySQL's errors: 1406 Data too long, 1264 Out of range,
  1292 Incorrect datetime value, 1265 Data truncated. Because they are in the table, SQLite
  enforces them too for whoever opens the file. Where it still differs (in the contract): MySQL
  rounds 3.7 into an INT, the CHECK refuses it; MySQL takes `2024-1-5` and writes `2024-01-05`,
  the CHECK refuses it.
- `a / b` is written `a * 1.0 / b` (MySQL's `/` never divides as integers); `DIV` is refused for
  now.
- An UPDATE's affected rows are the rows whose values changed (MySQL's count), unless the client
  sets CLIENT_FOUND_ROWS; only for tables with a rowid so far.

**An engine fix found on the way** (a difference from SQLite, so in the engine, not the
server): a CHECK's error never gave the constraint's name. SQLite says `CHECK constraint failed:
<name>` for a named constraint (on the column or the table) and the expression otherwise; so
does phai-sql now (`tests/more_dml.rs`, check_constraint_names_in_errors).

Tests: `tests/server.rs` (each strict error through the mysql command, the values that pass, 7 / 2,
and mysqli's affected rows of an UPDATE that changes nothing).

## 2026-11-28, night: ONLY_FULL_GROUP_BY in the server; the 13 unsafe blocks reviewed

**docs/dialect.md row 10** (`src/server/groupby.rs`): in a query that aggregates, each column the
SELECT list, HAVING or ORDER BY uses must be grouped, inside an aggregate, or of a table whose
whole PRIMARY KEY is grouped. Otherwise MySQL 8's errors: 1055 (with GROUP BY), 1140 (an
aggregate without GROUP BY), 1463 (HAVING). Checked on phai-sql's own parse of the query; a
session whose `sql_mode` lacks ONLY_FULL_GROUP_BY skips it, as MySQL does. MySQL finds more
functional dependences (a column = constant in WHERE, UNIQUE NOT NULL keys, joins on keys), so
some queries it takes are refused here, never answered differently. Test: tests/server.rs.

**The 13 `unsafe` blocks** (hardening, item 3): read one by one.
- `storage.rs` (fcntl / LockFileEx / UnlockFileEx / GetFileAttributesExW): plain structs zeroed
  and filled by the calls, synchronous file handles, NUL-terminated wide path, results checked.
  Sound.
- `datetime.rs` (FileTimeToSystemTime and friends, localtime_r): output structs only, every
  failure checked. Sound.
- `keyslots.rs` (DPAPI): sound, but **unlocking a Windows-user slot left the file key itself in
  the buffer DPAPI allocated, freed without being wiped.** Wiped now (volatile writes) before
  LocalFree, as phai-sql's own copies are zeroized.
- The server added none.

## 2026-11-28, night: fuzzing for an hour, and what it found

Hardening, item 3: two new targets (`fuzz/fuzz_targets/sidecar.rs`: a hot journal or a -wal of
any bytes beside a good file, opened, checked and written to; `mysql.rs`: what the server's
clients send first, through the MySQL rewrite and the binary parameters), seeds made by
`examples/fuzz_seeds.rs` (real hot journals cut at different writes, real -wal files, MySQL
statements as mysqldump writes them, parameters of each type). All four targets ran in parallel.

**Found:** after 39,000 inputs of `file`, `file/write.rs` `free_space` panicked on a damaged page:
the next freeblock's size was taken from the page unchecked, so the merged block could run past
the page (slice end 57,856 on a 512-byte page). Now it is checked (the page is then rewritten
whole, as for any free space that doesn't add up), and a block under 4 bytes is refused too.
Windows' fail-fast abort kept libFuzzer from saving the input, so the fix comes from reading the
code; the `file` target was started again on the fixed build. Soak after the fix: 10 minutes, OK.

## 2026-11-28, night: data safety for AI agents, the first four parts

Item 2 of "Next, in this order" (docs/blueprint.md, "AI agents and private data"). Done: limits,
safe mode, the audit log, the backup. Not yet: column labels and masking, the role `ai`, *Share
a copy*.

- **Limits per connection** (`Database::set_max_rows`, `set_time_limit`; memory for sorts was
  already `set_temp_memory`):
  - An answer with more rows than the limit fails with an error after that many rows, rather
    than handing over a part as if it were all.
  - The time limit is looked at as pages are read (every 64 pages, in `Pager::page`), so a
    runaway join or scan stops too; a write stopped halfway is rolled back like any failed
    statement. A commit, once started, isn't cut by it.
  - Both apply to the outermost query or statement only: the engine's own queries inside a
    statement (a CHECK, a generated column) don't count rows or start a clock of their own.
- **Safe mode** (`Database::set_safe_mode`, `PRAGMA phai_safe`): UPDATE and DELETE without WHERE
  are refused; DROP, ALTER TABLE and VACUUM need the person's confirmation. The program asks
  `Database::confirmation_token()` for a token, shows it to the person, and the statement after
  `PRAGMA phai_confirm = '<token>'` is allowed; a token works once. SQL can turn safe mode on
  but not off, and can't make a token: an AI that only has SQL can't get past it.
- **The audit log** (`Database::set_audit(Some(user))`): each change statement on the connection
  adds a line to `_phai_audit(id, at, user, statement, rows)`, inside the same statement, so a
  rolled-back change or a failed statement leaves no line. While it is on, statements can't
  insert into, change, delete from or drop `_phai_audit`. (Another SQLite program still can: the
  blueprint's "a record, not a proof" without the server.)
- **`Database::backup_to(path)`**: the database as it is at one moment, page by page inside one
  read (WAL frames included), written as a rollback-mode file, encrypted with the same key when
  the database is, flushed; it never writes over an existing file.

Tests: `tests/ai_safety.rs` (each limit, every refused statement of safe mode and the one-time
token, the audit log's lines through rollbacks and failures, **the audit log through a power cut
at every write with a 10-page cache** - the rows and the log are both from before or both from
after - and backups in rollback, WAL and encrypted mode, read by SQLite or opened with the key).

## 2026-11-28, night: private columns, masking, and the roles `ai` and `guest`

The rest of the blueprint's table, as its review decided (`src/sql/guard.rs`):
- **Labels:** the table `_phai_columns("table", "column", label, mask)`. `label` is `personal` or
  `secret`; `mask` is `phone` (081*****78), `national_id` (1*********123), `email`
  (s***@example.co.th), `address` (*** กรุงเทพ 10110: the last two words), `keep:H,T` (first H,
  last T characters), or nothing (`***`). `secret` is always `***`. A mask never shows more than
  half of a value. Only the rule is stored; the real value stays in the file.
- **Roles** (`Database::set_role(Role::Ai | Role::Guest | Role::Owner)`, only from the program):
  for `Ai` and `Guest`:
  - every write is refused (INSERT, UPDATE, DELETE, REPLACE, CREATE, DROP, ALTER, VACUUM, REINDEX,
    RETURNING, a pragma that sets something), and the file is left as it was;
  - a labelled column may appear only bare in the statement's own select list (or through `*`),
    and comes back masked; anywhere else - WHERE, HAVING, ORDER BY (by name, position or alias),
    GROUP BY, a join, DISTINCT, UNION / EXCEPT / INTERSECT, inside any expression, function,
    aggregate, window, CASE, CAST, COLLATE or subquery, a CTE, a view that reads it,
    a table-valued function - the whole statement is refused, naming the column;
  - a name that might be a labelled column counts as one; `*` over a table with labelled columns
    is refused where this check can't be sure which column is which (NATURAL / USING joins, a
    subquery in FROM);
  - `_phai_audit` can't be read (it holds statements as written, values and all), nor the rows
    or index entries of a table with labelled columns through `Database::rows` /
    `index_entries`.
- Checked when the statement arrives, on phai-sql's own parse of it, before it is planned.
- Not done: the owner's per-column exact-match exception with a rate limit; *Share a copy*;
  column encryption (later, by the blueprint).

The blueprint's "safe when", as tests (`tests/ai_masking.rs`):
- an `ai` connection tries 24 kinds of write: each refused, the file's contents unchanged;
- 49 ways of using a private column, and every function the engine has applied to one: each
  refused;
- every answer and every error is searched for the real values (any 6 digits in a row of a phone
  or ID number, an e-mail's name, an address's house and street, the secret notes): none comes
  back.

Both soaked (10 minutes, rollback and WAL, phai-sql's writers with `SOAK_CACHE=10`): OK. The whole
suite (37 test binaries) passes. Fuzzing, one hour each with nothing found: `sql` 49,081 inputs,
`sidecar` 11,117, `mysql` 574,481.

## 2026-11-28, night: the server's users get roles

`_users.phdb`'s `users` gets a `role` column (`owner`, `ai`, `guest`; an old file gets it added,
`owner` for the users already there; a role it doesn't know reads as `guest`, never as more).
`phai-dbserver <folder> --set-password <user> --role ai`. An `ai` or `guest` user's database is
opened with `Role::Ai` / `Role::Guest` and the blueprint's limits for the role, 1,000 rows and
5 seconds per statement; such a user can't CREATE DATABASE (1044). Test: tests/server.rs, an `ai`
user through the mysql command (the private column masked, a condition on it refused, a DELETE
refused).

Still to do for the blueprint's "Users and roles": SELECT only on the tables chosen per user (now
every table), and *Share a copy*.

## 2026-11-28, night: the second hour of fuzzing `file`

The `file` target, started again on the fixed build, stopped after about 25 minutes on a
**timeout**: a 1,494-byte file whose header says WAL mode and 6,291,459 pages. The open refused a
page count past the file's end only in rollback mode (fuzz finding 4); in WAL mode it trusted the
count, as the WAL may hold the pages past the end. But there was no WAL to hold them (the file
was in memory), so integrity_check walked six million pages (1.4 s, ten times that under ASan).
SQLite takes the size from the WAL only when the WAL has frames, else from the file, and calls a
larger header count damaged; now phai-sql does too, both without a WAL and with one that has no
frames. SQLite 3.50 says "database disk image is malformed" for the file; phai-sql now refuses it
on opening. The two older artifacts (an OOM and a timeout from the first fuzzing) stay fixed.

## 2026-11-28, night: information_schema (stage 6 begun)

`src/server/infoschema.rs`. When a statement names `information_schema` (as `information_schema.X`
or after `USE information_schema`), its tables are made in a database in memory from the schemas
of every served file, with MySQL 8's column names, and the client's query runs on them as
written (its WHERE, joins and ORDER BY are ordinary SQL there). Tables: SCHEMATA, TABLES,
COLUMNS (DATA_TYPE / COLUMN_TYPE from the declared type, lengths, PRI / UNI / MUL,
auto_increment, defaults), STATISTICS (the primary key and each index), KEY_COLUMN_USAGE,
TABLE_CONSTRAINTS, REFERENTIAL_CONSTRAINTS (foreign keys as `<table>_ibfk_<n>`, MySQL's naming),
VIEWS, TRIGGERS / ROUTINES / PARAMETERS / EVENTS / PARTITIONS (empty), ENGINES, CHARACTER_SETS,
COLLATIONS. SHOW DATABASES lists `information_schema` first, as MySQL does. Writing to it is
refused (1044).

What MySQL estimates (TABLE_ROWS, DATA_LENGTH, ...) is NULL: phai-sql keeps no estimates, and
counting would read whole tables. Each statement on it builds it again (opening every served
file): fine for a folder of a few databases, slow for hundreds. TRIGGERS is empty for now.

Test: tests/server.rs (TABLES, COLUMNS with backticks and DATABASE(), STATISTICS after USE, a
DELETE refused).

## 2026-11-29, early: mysqldump through the server, and back (stage 6's export / import)

`mysqldump` of a database, fed back through the server into another, gives the same tables and
rows, and dumping the copy gives the same dump (tests/server.rs, mysqldump_and_back). What it
took:
- **SHOW CREATE TABLE in MySQL's form** (`src/server/showcreate.rs`), made from the schema:
  backticked names, the declared types (an ENUM given back from its CHECK), NOT NULL, DEFAULT as
  written (expressions too), AUTO_INCREMENT, PRIMARY KEY, UNIQUE KEY and KEY (from UNIQUE
  constraints and indexes), named and unnamed CHECKs (not the server's own `phai_` ones, which
  the types bring back), foreign keys as `<table>_ibfk_<n>`, and MySQL's table options. SQLite's
  stored text couldn't be shown: through MySQL's dialect its double-quoted names become strings
  (a CHECK on `"name"` would then check the word "name"). An index on an expression, or a partial
  one, is refused (MySQL can't hold them).
- SHOW TABLE STATUS; SHOW TRIGGERS (refused when the table has triggers: they can't be shown in
  MySQL's form yet, and a dump that left them out would say nothing); information_schema.FILES
  and COLUMN_STATISTICS (empty); `SQL_NO_CACHE` dropped; `ALTER TABLE ... DISABLE / ENABLE KEYS`
  accepted (indexes are always up to date); **user variables** for SET (`SET @OLD_X = @@X, ...`,
  then `SET X = @OLD_X`), which mysqldump's files use. Reading `@x` in a query is still refused.
- **Foreign keys enforced** in every server connection, as MySQL's `foreign_key_checks = 1`
  (SQLite's default is off: a cascade silently didn't happen until this). `SET
  FOREIGN_KEY_CHECKS = 0` turns them off, as dumps do while loading. docs/dialect.md rows 26, 27.
- AUTO_INCREMENT's counter isn't in the dump (`AUTO_INCREMENT=n` isn't shown): after the import
  it goes on from the largest id, so ids freed at the end before the dump can be used again.
- mysqldump.exe takes `--password` through the console's code page (a Thai password fails); the
  test uses an ASCII one for it.

## 2026-11-29, early: division by zero in a write (docs/dialect.md row 5)

MySQL's strict mode refuses `x / 0` in an INSERT, UPDATE or REPLACE (1365 Division by 0) and
gives NULL in a SELECT. In those writes the server now wraps each divisor in `phai_nonzero(...)`,
a function of phai-sql's that fails on zero (a sign, then a number, string, parameter, name,
call or parenthesized group is the divisor; anything else is left as it was, never guessed). It
is only in the statements the server runs, never in a stored schema. Tests: the unit test of the
rewrite, and tests/server.rs (an INSERT with 10 / 0, an INSERT ... SELECT 1 / (2 - 2)).

## 2026-11-29, early: the tables chosen per AI, and *Share a copy*

- **`Database::set_readable_tables(Some(list))`**: an `ai` / `guest` connection reads only those
  tables and views; any other one named anywhere in a statement (a join, a subquery, through a
  view) refuses it. The owner's connection isn't limited.
- **The server's grants** (`_users.phdb`'s `grants(user, db, tbl)`, `phai-dbserver <folder>
  --grant <user> <database> <table>`): an `ai` or `guest` user reads only the tables granted to
  it, **none until one is** (refused rather than open by default). Its information_schema still
  lists every table's name and columns (no values).
- **`Database::share_copy(dest, &[(table, columns or None)], key)`**: the blueprint's *Share a
  copy*. The chosen tables, with only the chosen columns, are written to a new file; a private
  column goes in masked, as an AI's connection would see it; nothing of phai-sql's
  (`_phai_columns`, `_phai_audit`), no indexes, triggers or views. Encrypted when a key is given.

Tests: tests/ai_masking.rs (only_the_tables_shared; a_copy_to_share, which also searches the
copy's bytes for the real values), tests/server.rs (an ai user refused a table not granted).

**What is left of the blueprint's AI table:** column encryption with the user's key (set aside
for later by the owner). The exact-match exception is done (next section).

## 2026-11-29, early: the owner's exact-match exception for a private column

`_phai_columns` may have a column `lookups_per_minute`. When it is above 0 for a column, an `ai` /
`guest` connection may look that column up by exact value - `col = <constant or parameter>`, as
one of the AND-ed conditions of the statement's own WHERE - at most that many times a minute per
connection; the next is refused until a minute has passed. Each lookup tells whether the value
is there, so the limit is what keeps guessing slow. Anything else on the column (LIKE, OR, a
comparison with another column, inside a subquery) stays refused; a selected value still comes
back masked. Test: tests/ai_masking.rs, exact_match_lookups_when_the_owner_allows_them.

With this, every row of the blueprint's "AI agents and private data" table is done except column
encryption with the user's key, which the owner set aside for later.

## 2026-11-29, early: `COLLATE THAI`, for queries

docs/positioning.md's "2. ภาษาไทย", first half (`src/sql/convert.rs`, `Coll::Thai`). Thai words in
dictionary order: a leading vowel (เ แ โ ใ ไ) counts after the consonant it is written before
(it is said after it), so เก comes after กิ and before แก, not after every word that starts with
a consonant; tone marks and the other marks above (็ ่ ้ ๊ ๋ ์ ๎) only break ties (กา, ก่า,
ก้า); then the bytes, so different texts are never equal. Other characters keep Unicode's order.
It works wherever a collation does in a query: ORDER BY, comparisons, min / max, DISTINCT,
GROUP BY.

**Refused in a stored table or index** (CREATE TABLE, CREATE INDEX, ALTER TABLE ADD COLUMN with
COLLATE THAI): SQLite has no THAI collation, so it could neither check such a file
(integrity_check, the owner's rule) nor write to it. The blueprint expected an index with it
someday, chosen knowingly; that needs the owner's word that such a file may be one SQLite can't
check.

With a cluster (เปล่า) the vowel goes after the first consonant only (ป), as ICU's Thai rule
does; a dictionary that orders by the whole cluster would differ there. Not done: full-text
search that splits Thai words (the other half of "ภาษาไทย"). Test: tests/thai.rs (23 words against a dictionary's order; the
refusals).

## 2026-11-29, early: views through mysqldump

- `CREATE [OR REPLACE] [ALGORITHM = ...] [DEFINER = ...] [SQL SECURITY ...] VIEW`: MySQL's clauses
  about how and as whom a view runs are dropped (a view runs as the connection, as SQLite's do);
  OR REPLACE drops the view first; WITH CHECK OPTION is refused.
- SHOW CREATE TABLE / VIEW of a view gives it in MySQL's form (names in backticks, MySQL's
  strings); SHOW [FULL] COLUMNS / DESCRIBE of a view gives its columns, typed from their
  affinities.
- tests/server.rs's dump round trip has a view now (with a backticked alias and a quote in a
  string), and still gives an identical second dump.

## 2026-11-29, early: triggers through mysqldump

- SHOW TRIGGERS and SHOW CREATE TRIGGER give each trigger in MySQL's form, made from phai-sql's
  parse of it (`showcreate::mysql_trigger`): `CREATE DEFINER=... TRIGGER t AFTER INSERT ON x FOR
  EACH ROW BEGIN ...; END`, its statements' names in backticks and MySQL's strings, and SQLite's
  `a || b` written `CONCAT(a, b)` (MySQL's `||` is OR). A trigger MySQL can't hold is refused,
  naming it: WHEN, UPDATE OF columns, INSTEAD OF.
- CREATE TRIGGER in MySQL's form is taken: DEFINER dropped, a single statement put inside BEGIN
  ... END as SQLite's triggers need; FOLLOWS / PRECEDES and MySQL's compound statements (DECLARE,
  SIGNAL, loops) refused.
- CONCAT's rewrite puts in parentheses only where they change something, so a text given back as
  CONCAT and taken again comes out the same (the dump's round trip found that it grew by a layer
  each time).
- tests/server.rs's round trip has a trigger now: dumped, loaded back (after the rows, as
  mysqldump orders it), it runs in the copy; the second dump is the same as the first.

## 2026-11-29, morning: where the whole project stands (after the night's work)

For whoever picks this up next, and for the owner, who gave the night ("ทำให้หมดเลย", "ไม่ต้อง
มาถาม", "ให้ทั้งคืน"). The sections since "2026-11-28, end of the day" have the details. Nothing
was pushed; every piece is a local commit.

### Done tonight

- **Spilling and `PRAGMA cache_size`** (item 1): a transaction bigger than the cache writes its
  pages out before the commit, to the file with their originals in the journal or to the WAL as
  uncommitted frames; savepoints and statements keep what they need in a sub-journal. UPDATE and
  DELETE keep the rows they pick on disk past temp_memory. **The 100M-row insert in one
  transaction peaked at 35 MB** (the blueprint's budget: the 8 MB cache + 32 MB), and SQLite's
  integrity_check of the 6.9 GB file says ok: stage 3's "done when" is met. Soaked, crash tested
  (with a 10-page cache, plain and encrypted), sqllogictest still 622 of 622.
- **The dialect contract** (docs/dialect.md, 27 rows) and **stage 5**: phai-dbserver speaks
  MySQL's protocol; checked with MySQL 8.0's `mysql` and `mysqldump` and PHP 8.2's mysqli and PDO.
  MySQL's strict mode (lengths, integer ranges, dates, division by zero), ONLY_FULL_GROUP_BY,
  MySQL's `/`, UPDATE's affected rows, foreign keys enforced, MySQL's error numbers,
  information_schema, SHOW CREATE TABLE / VIEW / TRIGGER in MySQL's form, and a mysqldump (tables,
  a view, a trigger, foreign keys) that loads back into an identical database.
- **Data safety for AI agents** (item 2), all of the blueprint's table but column encryption
  (which the owner set aside): limits per connection, safe mode with the person's confirmation
  token, the `_phai_audit` log (through a power cut at every write), `backup_to`, private columns
  in `_phai_columns` masked for the roles `ai` / `guest` with every other use refused, the tables
  chosen per AI, the owner's rate-limited exact-match exception, *Share a copy*; and in the
  server, users with roles and grants.
- **`COLLATE THAI`** (positioning, "ภาษาไทย"): Thai dictionary order in queries; refused in a
  stored table or index, since SQLite couldn't check such a file.
- **Hardening** (item 3): the 13 `unsafe` blocks reviewed (one fix: the DPAPI buffer holding the
  file key is wiped now); fuzzing for hours on four targets (two new: a hostile journal / -wal
  beside a good file, and what the server's clients send); two findings on damaged files, fixed.

### For the owner to decide (nothing was decided for you on these)

1. **docs/dialect.md**: every row is a proposal. Its questions at the end: comparing text with
   numbers (row 14), collation `utf8mb4_bin` until a Thai one (2), `/` giving REAL rather than
   DECIMAL (4), ENUM sorting as text (8), DECIMAL (25).
2. **docs/positioning.md**'s two questions (who first, which picture of phai-sql) still stand;
   they decide what comes after this.
3. **TLS** (next item below) needs a certificate: making one changes this computer's
   certificate store, which wasn't done without asking.

### Next, in this order

1. **TLS for the server** (SChannel, as the blueprint says), then the slow salted hash on disk
   with the full authentication, as MySQL does. Needs: a certificate (a PFX the owner provides,
   or permission to make a self-signed one in the certificate store).
2. **The rest of stage 6**: phpMyAdmin 5.2 in Docker (a download: ask), HeidiSQL, DBeaver and
   phai-data's `wire.rs` (none on this computer); triggers and views in MySQL's form (SHOW CREATE
   TRIGGER / VIEW; mysqldump of a database with triggers is refused for now).
3. **Thai** (positioning, "2"): full-text search that splits Thai words; and whether an index may
   use COLLATE THAI (a file SQLite then can't check: the owner's call).
4. **Speed of writing**: with the same 8 MB cache, the last paired run gave 1.02 / 1.13 / 1.09
   times SQLite's time (insert / update / delete), but it was one run and SQLite's own time
   varies by a quarter between sessions: measure best of three before anything is published
   (facts.md). UPDATE / DELETE's memory (up to temp_memory) is where phai-sql is clearly above.
5. **Thai full-text search** needs a Thai word list to split words: a download (ask).

### Checked at the end of the night

- On the last commit: the whole suite, 38 test binaries, passes; sqllogictest 622 of 622 files,
  0 wrong. The soak after every change to the pager, the WAL and the B-tree writer. Fuzzing:
  `file` three hours (two findings, fixed), `sql`, `sidecar` and `mysql` an hour each (none).

### Things to know

- tests/server.rs needs `D:\DesktopServer\mysql80\bin\mysql.exe`, `mysqldump.exe` and
  `D:\DesktopServer\php82\php.exe` (or PHAI_MYSQL / PHAI_MYSQLDUMP / PHAI_PHP); without them it
  skips with a note.
- `examples/fuzz_seeds.rs` makes the seeds of the `sidecar` and `mysql` fuzz targets.
- `SOAK_CACHE=10` makes the soak's phai-sql writers spill.
- The owner's rules still hold: commit locally, push only when asked; ask before downloading;
  never read MySQL / MariaDB code; RustCrypto only; integrity_check on every file written; the
  soak after wal.rs, pager.rs or the B-tree writer.

## 2026-11-29, day: phpMyAdmin 5.2.3 against phai-dbserver (stage 6)

The owner pointed at `D:\DesktopServer\www\phpmyadmin` (5.2.3, already on this computer: no
download). Its own config.inc.php points at the owner's real MySQL and was not touched: a copy
was run under `php -S` on 127.0.0.1:8089 with cookie login to phai-dbserver on port 3307
(`--log`), driven through the browser pane.

### What works now (each tried through phpMyAdmin's pages)

- Logging in; the database list; creating a database; the table designer (a column with A_I
  becomes the PRIMARY KEY with AUTO_INCREMENT); the structure page with its indexes; inserting
  (Thai); browsing with Edit / Copy / Delete per row; editing; deleting; search (Thai with
  LIKE); the SQL box; export as SQL and CSV; **importing phpMyAdmin's own SQL export** into a new
  database ("Import has been successfully finished, 15 queries executed"): the copy is the same
  as the first, and SQLite's integrity_check is ok on both.
- Every other page of the sweep (server status, variables, engines, plugins, collations,
  routines, events, triggers, operations, relation view, zoom search, find and replace, the
  designer, the multi-table query) renders with no error. What the log still shows is
  phpMyAdmin looking for its own configuration database (`phpmyadmin`, not set up) and for
  `mysql.user` (refused with 1142; the privileges page then says "No Privileges").

### What was needed, as MySQL does it

- **ALTER TABLE in MySQL's forms** (`src/server/alter.rs`, docs/dialect.md row 29). phpMyAdmin's
  dump makes each table without keys, inserts its rows, then `ADD PRIMARY KEY`, `ADD KEY`,
  `MODIFY ... AUTO_INCREMENT, AUTO_INCREMENT=8`, `ADD CONSTRAINT ... FOREIGN KEY`. What changes a
  table's definition rebuilds it as SQLite's lang_altertable.html says (new table from the MySQL
  definition SHOW CREATE gives, rows copied, old dropped, new renamed, indexes made again), in one
  transaction with foreign keys off around it; a row the new definition refuses fails the whole
  statement and nothing changes. Keys and indexes become CREATE INDEX; `AUTO_INCREMENT = n` sets
  sqlite_sequence. CHANGE renaming a column carries the rename into the table's own keys and
  foreign keys. Refused (Unsupported): FIRST / AFTER, a table with triggers, a TEMPORARY table,
  renaming a column another table's foreign key points at, FULLTEXT / SPATIAL.
- **Foreign keys keep their names**: `CONSTRAINT fk1 FOREIGN KEY` is now read into the schema
  (`ForeignKey::name`), SHOW CREATE TABLE gives it back, and `DROP FOREIGN KEY fk1` finds it;
  only an unnamed one is shown as `t_ibfk_n`, as MySQL names it.
- **DDL commits first** (row 28): MySQL's implicit commit. `COMMIT` / `ROLLBACK` with nothing
  open does nothing.
- **Column origins** (`src/server/origin.rs`): a SELECT from one table sends each column's
  `table`, `org_table`, `org_name` and the key flags (PRI_KEY, UNIQUE_KEY, MULTIPLE_KEY,
  AUTO_INCREMENT, NOT_NULL). phpMyAdmin finds the row to edit or delete by them; without them it
  offered no Edit links.
- **Names in `db`.`table` form** (row 30): the current database's name is dropped; with none
  selected, a statement naming one database uses it for that statement (phpMyAdmin's search runs
  `SELECT ... FROM shop.items` with no database selected).
- **Functions and syntax phpMyAdmin sends**: `DIV` (row 4), `SUBSTRING_INDEX` (MySQL's meaning,
  in src/sql/func.rs), `CURRENT_ROLE()`, a unary `BINARY`, `CHARACTER SET` / `CHARSET` in an
  expression, `CONVERT(x USING utf8mb4)`, `COLLATE utf8mb4_*_ci` / `_bin` (row 2).
- **SHOW and information_schema**: SHOW TABLES FROM db (1049 if unknown), SHOW BINARY LOGS
  (1381, there is no binary log), SHOW MASTER / REPLICA STATUS (empty), SHOW STORAGE ENGINES;
  information_schema's USER_PRIVILEGES and the other privilege tables, PROCESSLIST, FILES,
  COLUMN_STATISTICS, PLUGINS, and ROUTINES / EVENTS with all of MySQL 8's columns (empty: there
  are none). `@@innodb_version`, `@@local_infile` (0: LOAD DATA LOCAL is refused).
- **SHOW GLOBAL STATUS counts for real**: connections, the most open at once, failed logins,
  questions, bytes received and sent, uptime; COM_STATISTICS the same. What phai-sql has no
  counter for (MyISAM's key cache) is 0.

### Not done, and why

- **The advisor page** (server status, Advisor) still lists its rules as failing: they read
  about 20 counters phai-sql doesn't keep (sort passes, handler reads, the query cache, slow
  queries). Making them up as 0 would give advice on numbers that aren't true, so they're left out.
- **The privileges page** reads `mysql.user`, which phai-sql doesn't have (users live in
  `_phai_users`); refused with 1142. A `mysql.user` built from phai-sql's users, as
  information_schema is, would make it work.
- **The structure page shows `integer` for `id`**, not `int`: the column made with
  AUTO_INCREMENT is stored as SQLite's `INTEGER PRIMARY KEY AUTOINCREMENT`, and SHOW COLUMNS
  gives the type stored. Cosmetic; SHOW CREATE TABLE gives `int`.
- **Four lock-wait timeouts (1205) seen once**, on `SELECT DATABASE()` during phpMyAdmin's
  import into a database made a moment before. Not reproduced since, by the `mysql` command or by
  a PHP script with two connections doing what phpMyAdmin did (scratch race.php). A SELECT with no
  table now runs on an in-memory database, which takes no lock on the file, so this statement
  can't wait any more; the cause is not known. If a 1205 comes back, `--log` shows each
  connection's statements in order.
- phpMyAdmin's configuration storage (bookmarks, tracking, the designer's saved pages) needs its
  `phpmyadmin` database made from its create_tables.sql; not tried.

### Tests

- tests/server.rs `phpmyadmin_import_and_alter`: phpMyAdmin's export form imported through
  mysqli's multi_query, then the next id after `AUTO_INCREMENT=8`, a foreign key refused (1452)
  and cascading, `DIV` and `SUBSTRING_INDEX`, a `shop`.`items` name with no database selected,
  the column flags, SHOW CREATE TABLE's key and foreign key; integrity_check on the file.
- src/server/alter.rs: a duplicate key leaves the table as it was; ADD CONSTRAINT, CHANGE (the
  name and the foreign key follow), DROP FOREIGN KEY by its name; what is refused.
- src/server/mysql.rs: DIV, and the database name dropped from names.
- Checked: the whole suite (38 test binaries) passes; sqllogictest 622 of 622 files, 0 wrong.
  No change to the pager, the WAL or the B-tree writer, so no soak.

## 2026-11-29, day: TLS through SChannel (blueprint stage 5)

### What was done

- `src/server/tls.rs`: the server's side of TLS through Windows' own SChannel (SSPI:
  AcquireCredentialsHandleW, AcceptSecurityContext, EncryptMessage, DecryptMessage), reached
  through windows-sys (already a dependency; two more of its features, no download). No TLS code
  of ours and no TLS crate. Written from Microsoft's SSPI documentation.
- As MySQL does it: the handshake offers CLIENT_SSL when there is a certificate; a client's
  SSLRequest (32 bytes with CLIENT_SSL) switches the connection to TLS, and the handshake
  response (the password with it) comes again inside TLS. `--require-tls` refuses a login outside
  TLS with MySQL's 3159 (`require_secure_transport`). `@@have_ssl` is YES with a certificate;
  SHOW STATUS gives `Ssl_version` (TLSv1.2 / TLSv1.3) and `Ssl_cipher` (the suite's IANA name,
  e.g. TLS_AES_256_GCM_SHA384; MySQL gives OpenSSL's names for TLS 1.2 suites, which differ).
- phai-dbserver: `--tls-pfx <file.pfx>` (the password from PHAI_TLS_PASSWORD, never the command
  line) and `--require-tls`. Listening on another address than loopback without --require-tls
  warns that passwords and data may cross the network unencrypted.
- **The key, and the owner's word on it (2026-11-29: "Import it")**: SChannel does its work in
  LSASS and won't use a key that is only in this process's memory (PKCS12_NO_PERSIST_KEY gives
  SEC_E_NO_CREDENTIALS, with or without CNG). So the PFX's key is imported into the user's CNG key
  store, and **deleted again right after AcquireCredentialsHandle** (NCryptDeleteKey): SChannel
  keeps what it needs in the credentials. Checked: `%APPDATA%\Microsoft\Crypto\Keys` held 135
  files before, while the server ran, and after the tests; nothing goes into a certificate store.
  If the process were killed between the import and the delete (microseconds), one key file would
  stay there.

### Tried

- `mysql` 8.0: `--ssl-mode=VERIFY_IDENTITY --ssl-ca=cert.pem` (the certificate and the name
  127.0.0.1 checked) on TLS 1.3, `--tls-version=TLSv1.2`, `--ssl-mode=DISABLED` refused with 3159.
- PHP 8.2: mysqli with MYSQLI_OPT_SSL_VERIFY_SERVER_CERT and PDO with MYSQL_ATTR_SSL_CA; a value of
  2.85 MB (Thai) sent in a prepared statement and read back the same (many TLS records each way).

### Not done yet

- Only on Windows: on unix `--tls-pfx` says so and stops (OpenSSL or rustls there is the owner's
  call: a crate, a download).
- No close_notify is sent when the server ends a connection (the client's is understood). TLS
  renegotiation and TLS 1.3 key updates from the client end the connection with an error.
- No client certificates (MySQL's X509 / REQUIRE SUBJECT).
- **A PFX with a non-ASCII password**: openssl.exe on Windows takes `-passout pass:...` in the
  console's code page, so a Thai password there makes a PFX whose password is something else.
  Make PFX files with an ASCII password (or from PowerShell's Export-PfxCertificate).
- `REPEAT()` (MySQL's) is missing; seen while testing, not needed by phpMyAdmin.

### Tests

- tests/server.rs `tls` (Windows): makes a certificate and a PFX with openssl.exe (PHAI_OPENSSL or
  `D:\DesktopServer\apache24\bin\openssl.exe`; skipped with a note without it), a wrong PFX
  password refused, then everything under "Tried" above, and integrity_check on the file written.

### Next, in this order

1. **The slow salted hash on disk and caching_sha2_password's full authentication** (now that
   TLS is there to carry the password): the stored form becomes a salted, slow hash; the fast
   path only for a user whose password was seen since the server started; outside TLS, full
   authentication needs the RSA key exchange, or is refused as MySQL refuses it.
2. **phpMyAdmin's last two pages**: Privileges (a `mysql.user` made from `_phai_users`, read-only)
   and the int / integer display.
3. The rest of stage 6 and after: as the morning's section lists (HeidiSQL, DBeaver, phai-data's
   wire.rs; Thai; the speed of writing measured best of three).

- Checked: the whole suite (38 test binaries, tests/server.rs now 5 tests) passes. Only the
  server and Cargo.toml changed: no sqllogictest or soak needed for this one.

## 2026-11-29, day: passwords as a slow salted hash, and caching_sha2's full authentication

### What was done, as MySQL does it

- **On disk, a slow salted hash**: `_users.phdb`'s `auth` is now Argon2id (RustCrypto's argon2,
  already a dependency; its default 19 MB, 2 passes), in PHC string form (`$argon2id$v=19$...`),
  with 16 random bytes of salt. A stolen `_users.phdb` can no longer be tried quickly against a
  list of common passwords. (MySQL uses SHA-256 crypt of 5,000 rounds; Argon2id is slower to
  attack, and the rule is RustCrypto.)
- **The fast path from memory only**: SHA256(SHA256(password)) is kept in the server's memory
  for a user who logged in with the full authentication since the server started, tied to the
  `auth` on disk then (a new password makes it stale). Fast path hit: `0x01 0x03`.
- **The full authentication** (`0x01 0x04`): inside TLS the client sends the password; outside
  TLS it asks for the server's RSA public key (byte 2), gets it as PEM, and sends the password
  (with its NUL, XORed with the scramble) under RSA-OAEP with SHA-1. A password sent plain outside
  TLS can't be decrypted and is refused. The RSA key (3072 bits) is made when the server starts,
  on a thread of its own, and never written anywhere: it is new each run (MySQL keeps a key
  file).
- **Users who aren't there** go through the same exchange against a hash no password matches,
  so the answers don't tell which users exist. Slow hashes run one at a time (19 MB each).
- **The form kept before** (32 bytes, SHA256(SHA256(password))) still logs in: it is checked,
  the full authentication is asked for, and the slow hash replaces it on disk (only if the
  password wasn't changed meanwhile). Tried on the phpMyAdmin test folder's `_users.phdb`: 32
  bytes before, `$argon2id$` after one PHP login, SQLite's integrity_check ok.
- **The owner's word (2026-11-29)**: RSA outside TLS, with RustCrypto's `rsa` **0.10** downloaded
  for its constant-time arithmetic (0.9, already on this computer, carries RUSTSEC-2023-0071,
  the "Marvin" timing attack on decryption, which is exactly this use). Downloaded with it:
  crypto-bigint 0.7, crypto-primes 0.7, pkcs1 0.8, pkcs8 0.11, der 0.8, sha1 0.11, sha2 0.11,
  digest 0.11, rand_core 0.10 and their small dependencies (the whole list: this commit's Cargo.lock). `sha1 = "0.11"` is a direct
  dependency too (to name OAEP's hash).

### What clients see

- `mysql` 8.0 without TLS: the first login after a server start needs `--get-server-public-key`,
  or the client itself refuses with 2061 "Authentication requires
  secure connection", exactly as with MySQL 8. After that, the fast path. Inside TLS, nothing to
  add. mysqldump the same.
- PHP's mysqli and PDO (mysqlnd) ask for the key by themselves: phpMyAdmin and PHP code work
  without TLS from the first login.

### Not done yet

- `--server-public-key-path` for clients needs the key in a file; it is only in memory, so a
  client can only fetch it (`--get-server-public-key`). Writing it out (with the private key
  kept, or made again each run) is a later choice.
- The key slots of blueprint "A user may have a slot" (a password unlocking a database's key at
  login) are not done; the full authentication now gives the password to the server, which they
  need.

### Tests

- src/server/auth.rs: the slow hash on disk, the cache (unknown until a full login, stale after a
  new password), the form before upgraded, the RSA exchange as a client does it (and a damaged
  ciphertext refused).
- tests/server.rs: `the_mysql_command` checks the 2061 refusal without the key and that
  `$argon2id$` is what is on disk; every plain-TCP `mysql` / `mysqldump` call now passes
  `--get-server-public-key`; `tls` logs in fully inside TLS; PHP's tests log in outside TLS.

- Checked: the whole suite (38 test binaries) passes. Only the server, auth and Cargo changed:
  no sqllogictest or soak needed.

## 2026-11-29, end of the day: everything not done yet

Asked for by the owner ("สรุปที่ยังไม่ได้ทำทั้งหมดไว้ก่อนซิ"). This is the list to start from; the
sections above have the details. The last commit before this section is 967ad2b; nothing pushed.

### Done today, in one line each

- phpMyAdmin 5.2.3 works against phai-dbserver (e94c28d); TLS 1.2 / 1.3 through SChannel
  (8436980); passwords as Argon2id on disk with caching_sha2's full authentication, RSA outside
  TLS (967ad2b). The whole suite passes; sqllogictest 622 of 622.

### Waiting on the owner (nothing decided for you)

1. **docs/dialect.md**: every row is still a proposal. The open questions: text compared with
   numbers (row 14), collation `utf8mb4_bin` until a Thai one (2), `/` giving REAL not DECIMAL
   (4), ENUM sorting as text (8), DECIMAL told or refused (25).
2. **docs/positioning.md**: who the first users are, and which picture of phai-sql. These decide
   the order of what follows.
3. **TLS on Linux / macOS**: SChannel is Windows only; OpenSSL or rustls elsewhere is a crate
   (a download) and a choice.
4. **Thai full-text search** needs a Thai word list (a download); and whether an index may use
   `COLLATE THAI` (a file SQLite then can't check).
5. **Column encryption** for AI data safety: set aside by the owner.
6. **phpMyAdmin in Docker**, as the blueprint's stage 6 says: it was checked with the copy already
   in `D:\DesktopServer` instead; Docker would be a download.

### The server and phpMyAdmin (stages 5 and 6)

- **phpMyAdmin pages still not right**: Privileges (it reads `mysql.user`, which isn't there: make
  a read-only one from `_phai_users`); Advisor (it reads ~20 counters phai-sql doesn't keep; left
  failing rather than made up); the structure page shows `integer` for an AUTO_INCREMENT `id`, not
  `int`; phpMyAdmin's own configuration storage (`phpmyadmin` database) never tried.
- **Four 1205 lock waits**, seen once during a phpMyAdmin import, cause unknown, not reproduced.
- **Other clients**: HeidiSQL, DBeaver, phai-data's `wire.rs` (none on this computer).
- **docs/dialect.md rows not finished**: 14 (text vs numbers), 16 (error numbers: the common
  ones only, the rest 1105), 18 (`LAST_INSERT_ID()` after a multi-row INSERT gives the last id,
  MySQL the first), 25 (DECIMAL), 27 (user variables: SET works, reading `@x` in a query is
  refused), 30 (two databases in one statement). The strict-mode CHECKs (rows 1, 3, 6) exist only
  on tables made through the server.
- **ALTER TABLE refuses**: FIRST / AFTER, a table with triggers, a TEMPORARY table, renaming a
  column another table's foreign key points at, FULLTEXT / SPATIAL indexes.
- **MySQL functions missing** when a client sends them: `REPEAT()` seen today; there will be more.
- **TLS**: no close_notify sent by the server; renegotiation and TLS 1.3 key updates end the
  connection; no client certificates (X509 / REQUIRE SUBJECT); a PFX made by openssl.exe with a
  non-ASCII password doesn't open (the console code page).
- **Logins**: the RSA key is only in memory, so a client can fetch it (`--get-server-public-key`)
  but not read it from a file (`--server-public-key-path`); key slots unlocked by the password at
  login (blueprint "A user may have a slot") not done.
- The server is still called a **preview** (docs/dialect.md).

### The engine, against SQLite (as listed on 2026-11-28; none of these touched since)

- ATTACH; EXPLAIN QUERY PLAN; ANALYZE; virtual tables (FTS5, R-Tree); triggers on WITHOUT ROWID
  tables; ALTER TABLE on a table with triggers; window functions in compound SELECTs; VACUUM of
  auto-vacuum, UTF-16 and encrypted files.
- **The unix file locks** are written but have never been run (no Linux or WSL here): run
  tests/concurrency.rs and tests/wal.rs on Linux.

### Speed and numbers for the website

- **Writing**: the last paired run gave 1.02 / 1.13 / 1.09 times SQLite's time (insert / update
  / delete) with the same 8 MB cache, one run only, and SQLite's own time varies by a quarter
  between sessions: measure best of three before docs/facts.md publishes it. UPDATE / DELETE's
  memory (up to temp_memory) is clearly above SQLite's.

### Outside this repo

- Phai Studio browsing a .phdb; phai-data using phai-sql.

### Next, in this order (unless the owner's answers above change it)

1. phpMyAdmin's Privileges page and the `int` / `integer` display (stage 6's "no error on any
   page", but for the Advisor).
2. The missing MySQL functions clients send (`REPEAT` and a sweep of the common ones) and
   dialect.md rows 18 and 27.
3. The speed of writing, measured best of three, then docs/facts.md.
4. The engine list above, by what users ask for first (ATTACH and EXPLAIN QUERY PLAN are the
   commonest).

## 2026-11-29, evening: UPDATE as SQLite runs it, and a benchmark against MySQL

The owner asked to compare phai-sql with SQLite and MySQL; the comparison found UPDATE through
the server 5.4 times slower than MySQL. The cause, and the rest of UPDATE's gap to SQLite, fixed:

- **CHECK constraints were run as a query per row** (`SELECT (check) FROM (SELECT ?1 AS a, ...)`,
  planned again for every row): 137 us a row on the server's strict-mode tables. Now each CHECK
  is compiled once per statement with the row's columns as parameters (`check_with_params`; a
  double-quoted word that is no column becomes a string, as SQLite takes it).
- **The fast UPDATE** (`update_fast` in src/sql/dml.rs), as SQLite runs the usual one: the rows
  picked first (rowid and new values only), then each row's record made from its old one with the
  columns not set copied as bytes (`record::splice_cell`); NOT NULL, STRICT and CHECK only for the
  columns set (SQLite skips the others: sqlite3ExprReferencesUpdatedColumn), UNIQUE and index
  changes only for the indexes that hold one. Not taken (the other way, unchanged): triggers, OR
  REPLACE, RETURNING, FROM, generated columns, foreign keys of or to the table, the rowid set,
  indexes on expressions or partial, WITHOUT ROWID. A row written before ADD COLUMN is read with
  its defaults and written whole.
- **A cursor for writing rows** (`write::Hint`): the leaf the last row was on, and the row's
  position; the next row is looked for there first. It is good only while the pager's new `shape`
  counter is unchanged: every whole page written, page given or freed, page count changed,
  transaction or statement ended or undone, and WAL snapshot read counts; a change made inside a
  page does not.
- **A row's cell written over in place** when its size stays (as SQLite's btreeOverwriteCell).
- **balance**: the path's interior pages are no longer read whole before it (`Node::lazy`: the
  window's children and dividers come from the page); a table leaf split over the same pages edits
  the parent's divider keys in place when they keep their size (990 of 1,175 balances in the
  measured UPDATE).
- In the other way too: indexes whose columns aren't set are left alone; old values moved rather
  than copied; foreign keys not looked for on a table that has none.

### Measured (best of several, this laptop varies up to twice between runs)

UPDATE of 100,000 rows (examples/sprof, WAL, an index on name; best of 5, alternating):

| | SQLite 3.54.1 | phai-sql before | phai-sql now |
|---|---:|---:|---:|
| `price = price` | 21 ms | 212 ms | 67 ms (3.2x) |
| `price = price * 1.1` (a quarter of the rows grow: splits) | 21 ms | 960 ms | 115 ms (5.4x) |
| `name = name || 'x'` on a tenth (the index changes) | 39 ms | | 66 ms (1.7x) |
| a table with the server's CHECKs (examples/check_update) | ~45 ms | 13,700 ms | ~340 ms |

Through the server (PHP mysqli, 100,000 rows, best of 3): UPDATE every row 5.43 s before, 0.171 s
now; MySQL 8.0.27 took 1.00 s in the earlier run (not run again with it).

### Not done: what the rest of the gap to SQLite is

- **The executor allocates a vector for every row it gives** (SQLite reuses its registers): about
  a quarter of an UPDATE's time on Windows' heap. Next: emit a reused `&mut Vec<Value>`.
- **balance still rebuilds the pages it spreads cells over** (reads them into Nodes, writes them
  whole), about 50 us each; SQLite edits cells in place. Next.
- phai-sql takes a column definition after a table constraint (SQLite refuses it), and refuses
  `WITH ... INSERT` (SQLite takes it): both found while testing, not fixed.

### Tests

- tests/update_paths.rs (7 cases against SQLite, files compared and integrity_check): indexes not
  set left alone, rows growing and shrinking (splits, overflow pages), generated columns and
  triggers (the other way), CHECKs as parameters, foreign keys, rows older than a column, STRICT,
  UNIQUE with OR IGNORE, WAL, the first error of two.
- Checked: the whole suite (39 test binaries), sqllogictest 622 of 622 files 0 wrong, the
  10-minute soak (pager.rs and write.rs changed).

## 2026-11-29, evening: rows lent by the executor, and the benchmark again

- **The executor lends its rows** (`run_core_ref`, `run_select_ref`, `select_each_ref` in
  src/sql/exec.rs): a plain core (no aggregate, no DISTINCT, not VALUES, one core, no ORDER BY)
  works each result row out into one vector used again for the next, as SQLite's registers are;
  `run_plan`, `run_stmt` (so `query_each`) and UPDATE's pick use it. The rest goes the way it went.
- **RowList is one flat list** (values and each row's length) with `next_into`, which moves a
  row into a vector used again: no allocation per row picked.
- **splice_cell** decides each field once per statement (`record::Splice`), checks affinity by the
  serial type without decoding, and asks for a new value only for the fields set. The leaf's search
  and the overwrite share one look at the page (`overwrite_hinted`); `row_payload` one too.
  Tree::write makes its page as the pager's shared bytes (one allocation; `Pager::put_page`).
- UPDATE of 100,000 rows against SQLite now (best of 5, alternating): `price = price` 2.1x,
  `price = price * 1.1` (splits) 3.9x, a tenth with an index 1.8x.

### The benchmark against MySQL 8.0.27 in the same round (PHP mysqli, 100,000 rows, best of 3)

| | phai-dbserver | MySQL |
|---|---:|---:|
| insert in one transaction | 13.48 s | 22.22 s |
| 500 single-row commits | 0.21 s | 0.41 s |
| 20,000 lookups by id | 3.55 s | 3.49 s |
| 5,000 lookups by index | 1.15 s | 1.10 s |
| count, sum, avg x5 | 0.059 s | 0.125 s |
| GROUP BY x5 | 0.120 s | 0.263 s |
| read every row | 0.124 s | 0.141 s |
| UPDATE every row | 0.107 s | 0.960 s |
| DELETE half | 0.247 s | 0.648 s |
| the server's peak memory | 38 MB | 489 MB |

MySQL ran with its defaults (binlog on, 128 MB buffer pool) in an instance of its own (port
3310, data in the scratchpad; the owner's MySQL on 3306 untouched). One writer only: many writers
at once, MySQL's strength, not measured. This laptop's times vary up to twice between runs: not for
the website yet.

### Checked

- The whole suite (39 test binaries), sqllogictest 622 of 622 files 0 wrong, the 10-minute soak.

### Next

- balance as SQLite's editPage (the owner's word): the pages a balance spreads cells over edited
  in place, the cells that stay not copied. First: time balance's parts.

## 2026-11-29, night: stage 6 done: every phpMyAdmin page, user accounts included

The owner: "ทำด่านที่ 6 ให้จบเลย". The blueprint's "done when" was met but for "no error on any
page": the Privileges page (it reads `mysql.user`) and the Advisor (it reads ~20 counters).

### What was done, as MySQL does it

- **The `mysql` schema, read-only, from phai-sql's own users** (infoschema.rs `add_mysql`):
  `mysql.user`, `db`, `tables_priv`, `columns_priv`, `procs_priv`, `proxies_priv`, `role_edges`,
  `default_roles`, `global_grants`, `password_history`, with MySQL 8.0's columns (from its manual)
  and types. An owner reads it (also `USE mysql`, `SHOW TABLES FROM mysql`, `SHOW COLUMNS FROM
  mysql.user`, prepared statements); anyone else gets 1142 / 1044 as MySQL answers a user without
  the right. Host is `%`: users here aren't tied to a host. `authentication_string` says a password
  is set, never the hash.
- **User accounts through SQL** (src/server/users.rs), on phai-sql's roles: CREATE USER (a guest),
  ALTER USER / SET PASSWORD, DROP USER, GRANT ALL PRIVILEGES ON *.* (owner), GRANT SELECT ON
  db.table (reads that table), GRANT USAGE and REQUIRE NONE / MAX_... 0 (nothing), REVOKE. Refused
  with what there is instead (1235): other rights, other hosts, RENAME USER; and leaving no owner.
  Only an owner (1227 otherwise). SHOW GRANTS gives each user's real rights (it said ALL for
  everyone before: wrong for ai and guest). `--log` doesn't write statements carrying a password.
  Checked in phpMyAdmin: the overview, Add user account (its exact statements), a user's
  privileges page, Remove selected user accounts.
- **SHOW GLOBAL STATUS counts for real** (src/counters.rs, and the server's stats): Com_select,
  Slow_queries, sorts and their rows and merges, full scans and their rows, Select_scan /
  Select_full_join, temporary results in memory and on disk, files opened and open, lock waits and
  locks taken, slow thread starts. Zero only where there is nothing to count (no query cache, no
  MyISAM key cache). The Advisor runs every rule, and its advice is true of phai-sql.
- **The server says it is 8.0.27** (was 8.0.0): clients pick syntax by the number; phpMyAdmin's
  CREATE USER needs 8.0.11 or later, else it uses PASSWORD(), which 8.0 removed.
- **MySQL's compound with parenthesized parts** (`(SELECT ...) UNION (SELECT ...) ORDER BY`), and
  **charset introducers** (`_utf8mb4'x'`, `_latin1 ''`, `_binary 'x'`).
- **SHOW COLUMNS / information_schema give `int`** for an AUTO_INCREMENT column and `enum(...)` for
  an ENUM (one function now, showcreate::column_type), and an ENUM's CHARACTER_MAXIMUM_LENGTH.
- SHOW BINLOG EVENTS (empty), default_authentication_plugin, open_files_limit, and the like.

### The page sweep

51 phpMyAdmin pages, each fetched and checked for errors: all clean. The one page that still errs,
Database > Tracking ("Undefined array key ddlog"), errs the same on MySQL 8.0.27 itself (checked:
the scratchpad's phpMyAdmin copy has the test MySQL on 3310 as server 2): it is phpMyAdmin's,
without its configuration storage. The server log, after the sweep: only phpMyAdmin looking for
its `phpmyadmin` database (not set up) and 1381 for SHOW BINARY LOGS (there is no binary log).

### Not done

- ~~phpMyAdmin in Docker~~: the owner (2026-11-29): not needed; the 5.2.3 in `D:\DesktopServer`
  is enough. Stage 6 is done.
- information_schema's own columns show as `longblob` in SHOW COLUMNS (its tables have no types).

### Tests

- tests/server.rs `user_accounts`: phpMyAdmin's add-user statements, SHOW GRANTS, `mysql.user` /
  `tables_priv` / `USE mysql` / SHOW COLUMNS, the parenthesized UNION, what the new user can and
  can't do, the refusals, the last owner kept, SHOW STATUS's counters and the version;
  integrity_check on the files.
- `the_mysql_command` now expects `int` and `enum('food','drink')`, as MySQL describes them.
- src/server/mysql.rs: the introducers and the parenthesized compound.

### Checked

- The whole suite (39 test binaries), sqllogictest 622 of 622 files 0 wrong, and the 10-minute
  soak (storage.rs's lock now counts the locks taken).

## 2026-11-29, night, end of the day: where the whole project stands

Read this first (it replaces "2026-11-29, end of the day: everything not done yet" above, which
was written before the evening's work). The last commit is the one with this section; nothing is
pushed. docs/blueprint.md's "Where each stage stands" has the same picture as a table.

### Every stage of the blueprint is done

- Stages 1, 2, 3, 4 (Windows), 4.5, the AI data safety, 5 (the server: TLS by SChannel, passwords
  as Argon2id with caching_sha2's full authentication) and 6 (phpMyAdmin: every page, user
  accounts included; the owner said the 5.2.3 in `D:\DesktopServer` is enough, no Docker).
- Checked on the last code commit (8e4f461): the whole suite (39 test binaries), sqllogictest
  622 of 622 files 0 wrong, the 10-minute soak.

### Done today, in one line each (the sections above have the details)

- phpMyAdmin working (e94c28d); TLS (8436980); slow salted hash + full auth, RSA outside TLS
  (967ad2b); UPDATE as SQLite runs it (d7f2063); the executor lending its rows (4a14461);
  stage 6 finished: `mysql` schema, user accounts, real status counters, version 8.0.27 (8e4f461).
- A benchmark against MySQL 8.0.27 (same machine, PHP mysqli, 100,000 rows): phai-dbserver ahead
  on almost every step, UPDATE 9x, the server's memory 38 MB against 489 MB; one writer only.
- docs/update-speed.md: UPDATE against SQLite (2-4x its time), what was tried (the editPage
  balance on branch `editpage-try`, no measured gain, not merged) and what to try next. The owner
  plans to give that to another session.

### For the owner to decide (nothing was decided for you on these)

1. docs/positioning.md's questions: who the first users are, which picture of phai-sql. They set
   the order of what follows.
2. docs/dialect.md: every row is a proposal; open: rows 14 (text vs numbers), 2 (collation), 4
   (`/` gives REAL), 8 (ENUM sorts as text), 25 (DECIMAL).
3. TLS on Linux / macOS (OpenSSL or rustls: a crate, a download).
4. Thai full-text search (a Thai word list: a download); an index on COLLATE THAI (a file SQLite
   then can't check).
5. Field encryption with the user's key (set aside).

### Next, in this order (unless the owner's answers change it)

1. **UPDATE's speed** (docs/update-speed.md; the owner may give it to another session): keep the
   write hint across a split, fewer pager lookups per row, pass 1 without the executor when there
   is no WHERE. Any change to write.rs / pager.rs: the soak.
2. **Insert speed** (~1.4x SQLite's at 1M rows) and the write numbers for docs/facts.md, measured
   best of three on an idle machine (this laptop varies up to twice between runs).
3. **Small gaps found today**: `WITH ... INSERT` (SQLite takes it, phai-sql doesn't); a column
   after a table constraint (SQLite refuses it, phai-sql takes it); `REPEAT()` and the other
   MySQL functions clients send; dialect.md rows 16, 18, 27, 30.
4. **Other clients** for the server: HeidiSQL, DBeaver, phai-data's `wire.rs` (none here).
5. **The engine against SQLite**: ATTACH, EXPLAIN QUERY PLAN, ANALYZE, virtual tables (FTS5,
   R-Tree), triggers on WITHOUT ROWID tables, ALTER TABLE on a table with triggers, windows in
   compound SELECTs, VACUUM of auto-vacuum / UTF-16 / encrypted files; the unix locks run on Linux.

### Things to know

- The test setup used today lives in the scratchpad (it may be gone): a phpMyAdmin copy on
  127.0.0.1:8089 with phai-dbserver on 3307 (user admin) and a MySQL 8.0.27 test instance on 3310
  (its own data folder, `--no-defaults`; the owner's MySQL on 3306 was never touched).
- tests/server.rs runs `D:\DesktopServer`'s mysql / mysqldump / php / openssl; without them it
  skips with a note.
- The owner's rules still hold: commit locally, push only when asked; ask before downloading;
  never read MySQL / MariaDB code; RustCrypto only; integrity_check on every file written; the
  soak after wal.rs, pager.rs or the B-tree writer.

## 2026-11-29, night: Phai Database Studio (`phai-dbstudio/`), made with Phai Studio

The owner's word: take the database designer out of Phai Studio (`D:\Project.NET\phai-studio`) into a
project of its own inside phai-sql, named `phai-dbstudio` ("Phai Database Studio" on screen), and
**design every window of it in Phai Studio**. What Studio can't do is fixed in Studio, not worked
around here: one project, two projects made better.

### What was done

- `phai-dbstudio/` made by Studio's own New Project (`phai-studio --new-project`), a workspace of its
  own (`[workspace]` in its Cargo.toml) so the engine builds and tests without Windows' UI crates.
- Its libraries by path, not copied: `phai-ui` and `phai-data` from `D:\Project.NET\phai-studio\crates`
  (both MIT, as phai-sql), so a fix there is a fix here; `phai-sql = { path = ".." }`.
- Two windows, each a `.phf` form with its `_ui.rs` written by Studio (`phai-studio --gen src`):
  - **MainWindow**: the Server Explorer down the left (each connection; a server's databases; the
    tables and views), the chosen table's columns on the right (name, type, null, key, default);
    File > Add Connection / Remove Connection, View > Refresh. A file named on the command line
    opens at once.
  - **ConnectDialog** (Add Connection): a tab for a phai-sql file (Browse, Encrypted + password) and a
    tab for a server (MySQL / MariaDB or PostgreSQL, host, port, user, password, database); Test
    connection; OK keeps it only when the fields are filled in.
- `src/source.rs`: files are opened with **phai-sql itself** (encrypted ones with `Key::Password`);
  servers go through phai-data, as Studio's Server Explorer talks to them. Each call opens and closes.
- Thai for every word (`src/text.rs`; the template's test catches a missing one).

### What Phai Studio got from it (phai-studio commits f441522, b38d967; not pushed)

- `phai-studio --gen [--check] <form.phf | folder>`: a form's code without a window (and `--check`
  for CI: ends with 1 when a `_ui.rs` is not what its form makes).
- The theme a debug build watches was `src/../theme.css` after saving a form; `theme.css` now.
- A folder named `phai-dbstudio` gave package `phai_dbstudio`; `-` is kept now.
- The build.rs Studio writes into every project had two clippy warnings; gone.

### Not done yet

- Connections aren't remembered between runs (phai-data has `to_lines` / DPAPI `protect`).
- phai-data still opens SQLite files with rusqlite (C SQLite). phai-dbstudio doesn't use that path
  (its files go through phai-sql), but Studio's own Server Explorer does. A hook in phai-data for
  the file engine would let both use phai-sql; not started.
- The Table Designer (phai-data's `schema.rs`: CREATE / ALTER from a design), the query window, the
  rows of a table, key slots and `COLLATE THAI` in the UI: the next forms, each designed in Studio.
- Clicking a table was not checked by picture (PHAI_SHOT can't click); the column list is covered by
  `source.rs`'s tests.

### Tests

- `cd phai-dbstudio; cargo test`: source.rs (tables, views, columns, defaults of a file; an encrypted
  file refuses a wrong or missing password) and the Thai check. `cargo clippy --all-targets` clean.
- `phai-studio --gen --check phai-dbstudio/src` says both forms are up to date.
- Pictures (`PHAI_SHOT`): the main window with a file open; ConnectDialog open in Studio's designer.
- phai-studio: `cargo test --workspace` passes; its drag-and-drop test
  (`words_dragged_from_one_control_drop_on_another`) failed once with 1004 and passed on rerun.
- The engine was not changed: no soak, no full suite needed.

## 2026-11-29, night: the Table Designer in Phai Database Studio

The owner: "the Table Designer, designed in full, and buffered - no form may flicker".

### What was done

- **TableDesigner** (`phai-dbstudio/src/table_designer.phf`, designed in Phai Studio): table name;
  tabs Columns (name, data type from a drop-down in the database's own words, allow nulls, primary
  key, auto number, default; Add, Remove, Move up, Move down), Indexes (name, columns, unique),
  Foreign keys (name, columns, the table it references from a drop-down, its columns, on delete /
  on update from a drop-down), SQL (the script the design makes, read only, Consolas); Save and
  Close; the status bar says what is wrong or how many statements will run, and Save is greyed
  until there is something to run. A rebuild (a change SQLite can't ALTER) asks first.
- MainWindow: a Table menu (New Table Ctrl+T, Design Table Ctrl+D, Delete Table), toolbar buttons;
  after a save the explorer is read again with the same node chosen.
- **Files go through phai-sql everywhere now**: phai-data got a file-engine hook
  (`sqlite::set_file_engine`), and `phai-dbstudio/src/engine.rs` puts phai-sql there. So
  phai-data's `table_def` and `design_script` (the same code Studio's own designer uses) read and
  write phai-sql files; `source.rs` is now only `file()` and `label()`.
- **No flicker**: phai-ui already double-buffers list, tree and grid and lays out with
  DeferWindowPos; what flickered was a tab's page, shown and hidden control by control. Studio's
  generated `show_page` now runs inside `win::without_flicker` (drawing stopped, drawn once). The
  explorer and the column list are filled with drawing stopped (suspend / resume layout).
- Command line, for pictures and tests: `phai-dbstudio file.phdb [--select t] [--design t | --new-table] [--page n]`.
  A file named there must exist (it used to be made, empty); Add Connection asks before making a
  new file, and Test connection makes nothing.

### What it found, fixed

- **phai-sql** (6588b86): ADD COLUMN on a table with table constraints wrote the column after them:
  SQLite then called the schema malformed and would not open the file. Now placed as SQLite
  places it, text kept byte for byte; a Pair test. Also `phai_sql::split_statements`.
- **Phai Studio** (455f641): the flicker above; a tab chosen in Loaded didn't show its page;
  25 glyphs missing from `glyph::NAMES`; the grid had no way to remove, move or choose a row.

### Not done yet

- Clicking Save in the window was not driven by a test (PHAI_SHOT can't click); its path is the
  tested one (`design_script`, then the statements in one session), checked in source.rs's tests
  with SQLite's integrity_check after each change.
- Remembered connections; the query window; the rows of a table; key slots in the UI.
- A view's design (it is a query) and triggers are not shown in the designer.

### Tests

- phai-dbstudio `cargo test`: 6 (a design made, changed by a rebuild, then by RENAME / ADD COLUMN,
  on a phai-sql file, SQLite's integrity_check after each; an encrypted file; Save's refusals; the
  Thai check). Clippy clean.
- phai-sql: the whole suite and sqllogictest 622/622, 0 wrong, after the engine change.
- phai-studio: `cargo test --workspace` passes; clippy's 6 warnings are the ones phai-ui had before.
- Pictures: each tab of the Table Designer on `orders` (columns, foreign key read from the file,
  SQL), a new table, the explorer with a table chosen.

## 2026-11-29, night: Phai Database Studio finished (the owner's list)

The owner: "finish phai-dbstudio's list, don't ask, decide and write it in HANDOFF". Every window
is a form designed in Phai Studio (`phai-studio --gen --check phai-dbstudio/src` says all 8 are up
to date); what Studio couldn't do was fixed in Studio.

### The list, done (a commit each)

1. **Query window** (5644a5e): F5 runs; .sql open / save; results to CSV; a split container (SQL
   above, result below, columns made per query); rows / changed / time in the status bar.
2. **Edit Rows** (5644a5e): cells, new rows, deleted rows, Save in one transaction by the primary
   key (phai-data's Binding: someone else's change to the same rows stops it); CSV in and out.
3. **Remembered connections** (2ff9202): `%APPDATA%\Phai Database Studio\connections.txt`,
   passwords and file keys kept by Windows' DPAPI.
4. **Key slots** (6eb7b7f): set up (from plain or one password), add a person, add the Windows
   user, remove, re-key; the recovery key shown once (RecoveryKeyDialog).
5. **Export / import** (ab61af7): Export as SQL (sqlite3 .dump's form, values through quote()),
   Run SQL File; with the CSV and .sql of items 1 and 2.
6. **Real-window tests** (4562f38): `--selftest <scenario>` drives the windows by messages;
   tests/windows.rs runs designer, rows, query and keys and checks the files.

### Decisions made without asking (the owner said so)

- **Edit Rows shows at most 1000 rows** (phai-data's MAX_ROWS), as SSMS's "Edit Top 200 Rows";
  the status bar says when there were more. Paging is not done.
- **A file's table without a primary key** is edited by its rowid (a hidden column); a server's
  can only take new rows (no key to find a row by). A view is read only.
- **Values are shown as SQLite shows them**: REAL as `25.0` (`phai_sql::real_to_text`), NULL as
  `NULL`. Typing `NULL` in a cell stores NULL (phai-data's rule).
- **Remembered: every connection added in the dialog, password included** (DPAPI, this Windows
  user only). Files named on the command line are that run's only.
- **A key slot file opens with a person's password, or with the Windows user when the password is
  empty.** The file key an unlocked slot gives is kept in memory for the run (Argon2id costs about
  half a second a try) and forgotten when the slots change.
- **A password in a slot needs at least 8 characters** (PersonDialog). The recovery key's OK is
  greyed until "I have kept it" is ticked, and the dialog has no close box.
- **Removing a person doesn't re-key** by itself: the window says to re-key afterwards (KeySlots'
  own rule: someone who kept the file key could still open it).
- **Opening a file never makes it by surprise**: a file on the command line must exist; Add
  Connection asks before making a new, empty one; Test connection makes nothing.
- **Export as SQL writes the whole database in one transaction**; a server's dump uses its own
  CREATE TABLE and quoting, and skips views (a view's text is the server's own).
- **The real-window tests run with `cargo test`** in phai-dbstudio: windows appear briefly but take
  neither the foreground nor the keyboard (phai-ui's PHAI_QUIET).

### What Phai Studio got (phai-studio a075c1a, b535456, 455f641, b38d967, f441522; not pushed)

`--gen`; tab pages without flicker; a tab chosen in Loaded shows its page; Grid set_columns,
rows_remove_at, rows_swap, select_row; every glyph named; files through an engine a program
chooses (phai-data); quiet mode, control_by_id, menu_command; the status bar's text readable.
Studio's own HANDOFF.md (kept out of its git) has the same list in Thai.

### What phai-sql got

The ADD COLUMN fix (6588b86); `split_statements`; `real_to_text`.

### Not done (beyond the list)

- Studio's own Server Explorer still opens files with rusqlite (it could set phai-sql as phai-data
  does here, but Studio would then depend on phai-sql's repository).
- Paging past 1000 rows; a view's design; triggers in the designer; MySQL / PostgreSQL were not
  tried against real servers from phai-dbstudio (phai-data's own tests cover its SQL).
- Running Selection only (F5 runs the whole SQL), as SSMS does when text is selected.

### Tests

`cd phai-dbstudio; cargo test`: 14 unit tests (designs, rows and conflicts, key slots from plain
and from a password, dump made again by phai-sql and by SQLite, CSV, remembered connections, Thai)
and 4 real-window tests. phai-studio `cargo test --workspace` passes, clippy as before.

## 2026-11-29, night: Phai Database Studio as phpMyAdmin lays it out; users and hosts; encryption; red

The owner, while trying it: "all white", then: lines and colour, right-click menus, tabs on the
right, Browse first then Fields, paging, copy phpMyAdmin's layout and make it beautiful, the
sidebar must move, a database chosen changes the right side as phpMyAdmin does, users (from this
computer or from outside) and GRANT as MySQL, a key to encrypt a phai-sql file, toolbar words,
real database icons with tables and fields under them, a field chosen as phpMyAdmin opens one,
views, logos for Phai Database Studio and phai-sql (approved), then red: hot, small, fast.
Only phpMyAdmin's layout and features were followed; its code (GPL) was not read.

### The main window now (phai-dbstudio/src/main_window.phf)

- **Explorer** (left, a split container: drag the bar; never narrower than 150; its width
  remembered in settings.txt): a database cylinder for a file or a database, a monitor for a
  server, a grid for a table, a magnifier for a view, and each table's fields under it (a key for
  the primary key's). Right-click: Browse, Edit Rows, New Query, Design / New / Delete Table, Run
  SQL File, Export as SQL, Key Slots, Refresh, Remove Connection (the node under the pointer is
  chosen first).
- **A table chosen** - tabs as phpMyAdmin's: Browse (a filter on the page on top; under the table, red paging buttons first / previous /
  rows a-b of n, page p of q / next / last, and rows per page 25-1000),
  Structure (fields, indexes, foreign keys, Change Structure), SQL (starts
  `SELECT * FROM t WHERE 1`), Search (an operator and a value a column, every value a parameter),
  Insert (a value a column, Null ticks, "then insert another"), Export (SQL or CSV), Import (a CSV
  in one transaction, or a SQL file), Operations (rename, copy with or without rows, check,
  optimize, empty, delete).
- **A field chosen** - the column's own tabs, as phpMyAdmin opens a column: **Change** (name,
  type, default, nulls, primary key, auto number; the SQL it would run shown as it is typed;
  Save - asked first when the table must be made anew; Drop Column, asked first) and **Values**
  (its values, the most frequent first, up to 1000). A view's field is shown greyed.
- Search: a value typed alone is enough - a text column finds rows containing it (LIKE %...%), a
  number column rows equal to it (=), the operator filled in for it; a line above says so.

### Every tab tested through the real window (phai-dbstudio/tests/windows.rs, 15 tests)

The owner: test everything, without being told. Each test starts the program on a scratch file,
drives it by messages (no mouse, no keyboard, nothing taking the foreground), answers its
questions Yes or No as a person does, and then SQLite checks the file (integrity_check):
the field's Change (rename; a default, which makes the table anew - No, then Yes), Drop Column
(No, then Yes), Values; the explorer clicked - table, field, field, database, view, table - and
the right side following each; Search (a value alone, a number, IS NULL, Clear); Insert; paging
(next / last / previous / first greyed where they should be, 50 rows a page); Operations (copy
with rows, rename, check, empty No then Yes, delete); Export CSV and SQL (the SQL makes the table
again in a new file), Import a CSV and a SQL file; the database's SQL, Structure, Export, Import,
Check, and Encryption (keys not the same refused; encrypted - the key opens it, nothing else
does; Remove Encryption No, then Yes). What Phai Studio got for it (phai-studio 23c2f9f): in
quiet mode a message box is never activated, and file dialogs take their answers from
PHAI_FILE_ANSWERS. The tests run one program at a time; the crates under phai-dbstudio build
optimised even in a debug build (PBKDF2's 256,000 rounds took minutes unoptimised).
Then the owner: why Open Table, why Change Structure - edit the fields on the page itself; and
the Values tab needs paging. So: the table's **Structure tab is the designer now** - its fields,
indexes and foreign keys edited in place (data types and referenced tables offered, ticks for
nulls / key / auto number / unique), Add / Remove / Move a column, Add / Remove an index or a
foreign key, the SQL it would run under them, Save (asked first when the table is made anew).
The toolbar's Design and the explorer's Design Table open that tab; the Table Designer window is
for a new table only, and both share src/design.rs. The database's Structure tab: New Table
first, Open Table gone - a double-click opens a table on Browse, its right-click menu opens
Structure, Search or Insert, or empties or deletes it. The Values tab is paged as Browse is
(red buttons, values a page). Window tests for each (18 now); Phai Studio got PHAI_MENU_ANSWERS
for a test to choose from a context menu (phai-studio, after 23c2f9f).
Then the owner: paging belongs in Phai Studio's grid, so both projects have it ("anything good
goes into Studio too"), with page number buttons (how many: a property). Phai Studio 88e4cb2: a
grid's `page_size` puts a paging bar under its rows - arrows, page numbers (`page_buttons`, 7:
`1 ... 4 5 [6] 7 8 ... 40`), "Rows a-b of n", rows a page; the grid pages its own rows, or with
`page_changed` heard the program fills each page (`page()`, `page_size()`, `fill`, `set_total`,
`move_to_page`). Browse and Values now use it; their hand-made bars are gone. phai-ui tests cover
both ways, the slots and the bar under a horizontal scroll bar.
Not driven by a window test: a server connection's Users tab (accounts.rs tests it against
phai-dbserver), the Table Designer's every field, the right-click menu.
- The icon: 16-48 px drawn on their own (simplified, sharpened), the .ico holds 15 sizes, and
  phai-ui picks the one for the window's DPI (phai-studio e45178c), so the taskbar's is sharp.
- **A view chosen**: the same tabs; Insert, Import, rename, copy and empty greyed with why; its
  SQL tab holds `DROP VIEW ...; CREATE VIEW ...` to change it (MySQL: CREATE OR REPLACE).
- **A database chosen** - the database's own tabs, in the same place: Structure (its tables:
  rows, fields, indexes; Open Table, New Table), SQL, Export, Import, **Users** (a server's
  accounts: who, from this computer or anywhere, rights; Add / Edit / Remove through UserDialog -
  or, for a file, its key-slot people), **Encryption** (a file: its state; a new key typed twice
  encrypts it or changes its key; Remove Encryption; Key Slots), Operations.
- Toolbar with words under the icons; the program's icon; a red theme (accent #d42a3c).

### Decisions made without asking

- Users and GRANT go through MySQL's own statements (src/accounts.rs), so the tab works on MySQL /
  MariaDB and on phai-dbserver alike; the rights offered are phai-sql's model (everything, or
  SELECT on the tables ticked). PostgreSQL: a note to use SQL (CREATE ROLE).
- A file has no accounts: its Users tab lists who has a key slot.
- Encryption keys need 8 characters; a file with key slots changes its key in Key Slots (Re-key);
  removing the encryption of a key-slot file removes its `-keys` file too (asked first).
- The leaf in the red logos stays green (it is the bamboo's). The logos' tagline says only what is
  measured: small, light on memory, fast - not "faster than SQLite" (its writes take ~1.4x).

### phai-dbserver: a user from this computer only, or from anywhere (an engine change)

`CREATE USER 'u'@'localhost'` makes a user who may log in from this computer only (127.0.0.1,
::1); `'u'@'%'` from anywhere - as MySQL's accounts. One host a user here: `'u'@'%'` beside
`'u'@'localhost'` is refused (1235); naming the other host finds no such account (1396, 1141,
1133), as MySQL answers. Kept in `_users.phdb`'s new `host` column (an older file reads `%`).
mysql.user and tables_priv show the host; SHOW GRANTS FOR 'u'@'h' checks it. A local-only user
logging in from another computer gets 1045 with the client's address, after the same wait as a
wrong password. Tests: tests/server.rs (the mysql command), auth.rs `may_connect`, and
phai-dbstudio's accounts.rs end to end through phai-data against an in-process phai-dbserver.

### What Phai Studio got (phai-studio d01c3cd and the commits before it; not pushed)

`page_of` (two tab sets on one form, `show_tabs_<id>`), `toolbar_text = "below"`, tree icons and
`select_at` on a right-click, labels taking a CSS background, `win::visible_flag`, Grid
`set_columns`, the quiet mode / `control_by_id` / `menu_command` / the status bar's text for tests,
glyphs DATABASE TABLE KEY FIELD, the Thai scanner reading `\u{...}` in a literal.

### Brand

docs/brand/make_logos.py draws both logos (SVG, PNG) and phai-dbstudio.ico, in red; approved by
the owner on 2026-11-29. The website (phai-sql.monrak.net) is not changed yet.

### Not done

- A server connection's Users and Encryption tabs were tested by code (accounts.rs against
  phai-dbserver), not by picture with a saved server connection.
- MySQL or PostgreSQL servers other than phai-dbserver were not tried from phai-dbstudio.
- The website's colours and logo.

## 2026-11-29, night: Gemini's UPDATE branch reviewed; three old SQLite differences fixed

### The branch (not merged)

Gemini (in Antigravity) worked in its own copy, `D:\Project.Rust\phai-sql-agy`, branch
`speed-update`, from 9517d65: 669e656 (one-pass leaf engine, cells replaced in place), 4f452c6
(page-at-a-time leaf engine, a flat register VM for SET/WHERE/CHECK in exec.rs, pooled page
buffers, the journal's originals from the cache), 6a08b24 (index changes sorted and batched with
IxHint, `Pager::try_modify`, runs of pages written in one write), about 4,000 lines. A round 4
(WAL checksum unrolled, a reused WAL buffer, an INSERT append hint not called yet) is left
uncommitted there: it stopped on Gemini's quota. Fetched here as `refs/agy/speed-update`; it
merges with main without conflicts (git merge-tree).

Checked on 6a08b24:
- the whole suite, 39 binaries: ok;
- the 10-minute soak: ok (integrity_check ok, rollback and WAL);
- a random UPDATE test (24,000 UPDATEs over plain, CHECK, STRICT and UNIQUE tables, 16 runs,
  each run's every result written out), run on 9517d65 and on 6a08b24: the same results
  everywhere but one statement, where 6a08b24 gives SQLite's error and 9517d65 didn't (the old
  loop evaluated a later row first); every file integrity_check ok;
- check_update (100,000 rows, best of 5, twice each, side by side): phai-sql 73-187 ms before,
  22-65 ms on the branch; SQLite 29-63 ms in the same runs. The gain is real; "faster than
  SQLite" is within this laptop's noise for some rows.
- sqllogictest not run (the owner's word: not now).

What to look at before merging:
- `testing::is_active()` routes fault-injection runs around the new batched writes (database.rs
  commit, wal.rs append and checkpoint): crash tests never run the new code. The writes are
  equivalent for crash safety (the journal is synced first; a torn run is a torn page), but the
  crash tests should cover them: make the fault injection count bytes or pages instead.
- The flat VM (exec.rs `FlatOp`) evaluates SET/WHERE/CHECK itself for the usual UPDATE: lower,
  upper, length, typeof, arithmetic, comparisons. A function a program registers with the same
  name (lower) would be bypassed there. The random test found no difference from the old path.
- No HANDOFF, no docs/update-speed.md, no tests of its own came with it.

### Three old differences from SQLite, fixed (in 9517d65 and on the branch alike)

The random test's SQLite side found them, each there before the branch:
- `-0.0` as text was "-0.0"; SQLite 3.54 writes "0.0" (sqlite3FpDecode gives a zero no sign):
  CAST, quote, ||, a TEXT column, JSON (src/sql/convert.rs `real_to_text`).
- A STRICT table's ANY column took NUMERIC affinity ('12' became 12, 3.0 became 3); SQLite keeps
  the value as it comes (src/schema.rs). In a table not STRICT, ANY stays NUMERIC.
- STRICT's error named an integer "INTEGER value"; SQLite says "cannot store INT value in BLOB
  column s.b" (src/sql/dml.rs, both places).

Tests: tests/real_text.rs `negative_zero_as_text`, `strict_any_and_type_errors` (Pair, against
SQLite).

### Not done

- printf/format is far from SQLite's: no `!`, `#`, `,` flags, `%g` ignores its precision, no `*`
  width (`printf('%!.15g', x)` comes back as the text "%!.15g"). Found while checking -0.0.
- Merging the branch: the owner's word. Then a HANDOFF section and docs/update-speed.md's table.

## 2026-11-29, night: Gemini's UPDATE branch merged

The owner's word ("Merge it"). `refs/agy/speed-update` (669e656, 4f452c6, 6a08b24) merged into
main; round 4, uncommitted in phai-sql-agy, is not in it. One conflict, in src/sql/dml.rs: the
branch moved update_fast's NOT NULL / STRICT checks into `check_constraints`; its side was taken
and aa438c5's "INT value" carried into it.

Checked on the merge: the whole suite and the 10-minute soak (the results in the merge commit's
message). Before the merge, on 6a08b24: the random UPDATE test, check_update (see the section
before this one).

Still open, from the review:
- fault injection doesn't reach the batched writes (`testing::is_active()` in database.rs,
  wal.rs): make the crash tests cover them;
- the flat VM bypasses a program's own function of a built-in name (lower, length...);
- sqllogictest not run on the merge (the owner: not now); run it before the next push;
- docs/update-speed.md's sprof table not measured again.

## 2026-11-29, night: the crash tests reach the batched writes

The merged branch wrote runs of pages (the commit's dirty pages, WAL frames, a checkpoint's
pages) in one write, but only when fault injection was off (`testing::is_active()`); a crash test
took the old page-at-a-time loop, so the new code was never cut.

Now the runs are always built and placed the same way, and only their last step differs:
`storage::write_run` writes the run in one write, or, while the crash test is armed, one write
per page (per frame in the WAL), so a cut can land between any two pages of a run, tearing the
page it lands on, as a power cut may. The number of cut points stays what it was. An encrypted
file still writes a page at a time (each page is encrypted on its own).

Checked: in power_cut_at_every_write and power_cut_at_every_write_in_wal_mode, 520 runs of 129
pages and 39 of 38 were written under an armed crash test (counted once, the counter removed);
every crash test passes (write, wal, spill, journal_modes, more_dml, vacuum, auto_vacuum,
crash_encrypted, ai_safety); the whole suite; the 10-minute soak.

Left from the review: the flat VM bypassing a program's own function of a built-in name;
sqllogictest on the merge.

## 2026-11-29, night: printf() and format() as SQLite writes them

### What was done

printf/format was a simplified version (the last section's "Not done"). It is now SQLite's
`sqlite3_str_vappendf` (printf.c, read in the bundled sqlite3.c of libsqlite3-sys 0.40, SQLite
3.54.1), ported line by line in a file of its own, src/sql/printf.rs; func.rs only calls it.

As SQLite does it:
- Every conversion printf.c knows: %d %i %u %x %X %o %p %r (1st, 2nd, 3rd, 11th, -22nd) %c %s
  %z %q %Q %w %j %J (JSON strings) %f %e %E %g %G %n %%. %T and %S are SQLite's own (not for
  SQL): there, as at any unknown conversion, the text ends and what was written so far is the
  result (`printf('a%yb')` is 'a'). A `%` at the very end is kept.
- Flags `-` `+` ` ` `#` `!` `0` `,`, in any order, widths and precisions written or taken from
  an argument (`*`, a negative width left-justifies, a negative precision is none), `l`/`ll`;
  the odd orders SQLite rejects (`%5-d`, `%l5d`) end the text as it does.
- Floats through sqlite3FpDecode, ported to src/sql/fpconv.rs (`fp_decode`, with
  sqlite3Fp10Convert2 for the 17-digit round-trip check): at most 16 significant digits, 20
  with `!` (`printf('%.20f', 0.1)` is 0.10000000000000000000, `%!.20f` 0.1000000000000000056);
  `%g`'s precision; `#` keeps the point and zeros, `!` removes trailing zeros but keeps ".0";
  `-0.0` prints without a sign but `-0.0001` as `%.2f` is "-0.00"; `%#f` drops the sign of a
  value shown as zero; Inf is "Inf"/"-Inf"/"+Inf", and with the `0` flag it is printed as
  9e999 (a thousand digits), as SQLite does; NaN is "NaN", "null" with `0`.
- Arguments as SQLite reads them (sqlite3_value_int64 / _double / _text): missing ones are 0,
  0.0 or NULL; text stops at a NUL; a blob gives its own bytes; `%c` of NULL or '' is a NUL
  character; the format may be a number or a blob.
- `printf()` with no arguments, or with a NULL format, is NULL (it was an arity error here).
- Widths and precisions in bytes, in characters with `!` (also %c, always characters).
- A result that would reach SQLITE_LIMIT_LENGTH (1,000,000,000 bytes) is "string or blob too
  big", checked before anything is allocated (`printf('%1000000000d', 1)`, `%*d` with
  2147483647, `%.2000000000d`).

### Not done

- Text that isn't UTF-8 (a byte precision that cuts a character: `printf('%.1s', 'é')`, or a
  blob's bytes) becomes U+FFFD, as everywhere text is held here (value.rs); SQLite hands the
  bytes over. The test compares SQLite's bytes read the same way.
- SQLITE_LIMIT_LENGTH can't be changed (there is no sqlite3_limit here).
- The old `fixed()` in func.rs (exact decimal digits) is still what round() uses; SQLite's
  round() goes through its own code, not checked again here.

### Tests

tests/printf.rs `printf_matches_sqlite`: 76,378 printf calls run by both, the text compared:
a fixed table of 136 formats (every conversion, flag and odd order above) over 94 values
(integers to the i64 ends, reals with -0.0, 1e308, f64::MAX, subnormals, halves that round,
infinities; text with quotes, controls, Thai, a 4-byte character; blobs with NULs; NULL),
`*` widths and precisions -12..25, and 60,000 random formats (up to 3 fields, random flags,
widths, precisions, `*`, `l`, words around). About 5 s. A changed digit limit (16 to 15) makes
4,151 of them differ, so it does see. sqllogictest not run: none of its files uses printf.

## 2026-11-30: the paging bar's page numbers take a click again; paging on the web (Phai Studio)

The owner: the page numbers under Browse could not be clicked, and Studio's HTML (the web
version of a form) should page too. Both are in Phai Studio (`D:\Project.NET\phai-studio`),
so every program made with it gets them.

### Why a click did nothing

Clicks sent to the program as messages changed the page every time, so the logic was right.
The bar itself was not there: after the Structure tab (or any other) and back to Browse, the
bar's window stayed hidden while its picture stayed on the screen, and a click went to the grid
under it. A tab's page is changed with the form's drawing off (`win::without_flicker`); with
drawing off, Windows sends WM_SHOWWINDOW *before* it changes the grid's WS_VISIBLE, and no
WM_WINDOWPOSCHANGED after. The grid placed the bar (and the find box) by its WS_VISIBLE, so it
got it backwards: shown when the grid was hidden, hidden when the grid came back. Now
WM_SHOWWINDOW's own "shown or hidden" is used (`place_bar_as` / `place_find_as` in grid.rs).

### Paging on the web

phai-web (the same `phai_ui` API on a web page) has a grid's paging as Windows has it:
`crates/phai-web/src/pager.rs`. Both kinds: the grid pages its own rows (edits on a page kept
when another is shown), or the program fills each page (PageChanged is the grid's DOM event
`phai-page`; hearing it turns that on, as on Windows). The bar is a `div.phai-pager` under the
rows, held at the bottom while they scroll, wrapping on a phone; its buttons take the theme's
`button.pager`, `pager-page`, `pager-current`, `pager-gap`. Which page numbers show
(`page_slots`), how many (7) and the rows a page offered are one file both use:
`crates/phai-ui/src/paging.rs` (phai-web takes it by `#[path]`). Studio's web code generator
writes `set_page_size` / `set_page_buttons` from PageSize / PageButtons and hears `page_changed`.

While trying it in a browser, two web bugs came out and were fixed: filling a page reset the
bar to page 1 (the program's paging empties the grid before it fills it), and choosing the rows
a page didn't ask the program for the page (Windows raises PageChanged then; the web now does).

### Not done

- dbstudio itself does not build for the web (it opens files and databases on this computer);
  the web paging was tried in a page built from a small form of its own (two grids: 53 rows of
  its own, 100,000 the program's), not in dbstudio.
- A real mouse click from a script was refused here; the tests check that what is under a page
  number is the button (ChildWindowFromPointEx from the form down) and then send the button its
  mouse press and release.

### Tests

- phai-ui `the_paging_bar_follows_the_grid_when_a_tab_changes`: hides and shows the grid with
  drawing off, as a tab does; the bar follows, and page 2's button is what is under its middle.
  Fails without the fix ("the bar hidden with the grid").
- phai-form `a_grid_s_paging_reaches_the_page`: the web code sets PageSize and PageButtons and
  hears `phai-page`; the bar's CSS and the theme's pager classes reach the page.
- dbstudio `browse_pages_through_a_table` (selftest `paging`): `bar_click` now refuses when
  what is under the button is not the button, then sends a mouse press and release; after
  paging, Structure and back to Browse, the bar hidden and shown again, page 2 clicked. Fails
  without the fix (waited for the bar hidden on Structure).
- In a browser (Claude's): page numbers, arrows, rows a page, both kinds of paging, an edit
  kept across pages, a double-click on the bar adding no row, a phone-width screen.

## 2026-11-30: the table's SQL tab as phpMyAdmin's: its fields, statements to start from, Format

The owner: on a table's SQL tab, the fields to choose from as phpMyAdmin has them.

### What it does

- The title says where the SQL runs: "Run SQL query/queries on table orders:" (a server's
  `db.table`; a SQLite file's table alone - its one database is "main").
- The box starts with `SELECT * FROM "t" WHERE 1`, as before. Beside it, the table's fields
  (several may be chosen); a double-click on one, or `<<` with the chosen ones, puts their names
  in at the caret, quoted as the connection quotes (`"a"` for SQLite and PostgreSQL, `` `a` ``
  for MySQL), commas between.
- SELECT * / SELECT / INSERT / UPDATE / DELETE write the statement to start from, as phpMyAdmin's
  buttons do: `SELECT "id", "name" FROM "t" WHERE 1`, `INSERT INTO "t" ("id", "name") VALUES
  ('[value-1]', '[value-2]')`, `UPDATE "t" SET "id" = '[value-1]', ... WHERE 1`, `DELETE FROM "t"
  WHERE 0` (nothing deleted until the rows are written). A view's INSERT, UPDATE and DELETE are
  greyed. Clear empties the box.
- Format lays the query out a clause a line, keywords in capitals (SELECT / FROM / WHERE ... on
  lines of their own, what they take indented, a list's items a line each, AND / OR starting
  their lines, joins on one line, a blank line between statements). Only spaces, line ends and
  keywords' case change: strings, quoted names (with doubled quotes and MySQL's `\'`) and
  comments stay as written; formatting twice gives the same text.

The formatter and the statements are Phai Studio's (`phai_data::sqltext`), so Studio has them
too: Data > Format Query lays out the query file in front (one undo step).

### Not done

- phpMyAdmin's options under the box (Bind parameters, Show this query here again, Retain query
  box, Rollback when finished, foreign key checks) are not here. The box keeps the query after Go
  already; Rollback would need the statements run on one connection in a transaction, and
  `Connection::query` opens one each time.
- Format knows the usual clauses; anything else (CREATE TABLE's columns, CASE) keeps its words on
  one line.

### Tests

- phai-data `sqltext`: five tests - clauses a line (SELECT with a join, GROUP BY, ORDER BY, LIMIT;
  UPDATE; INSERT; DELETE with BETWEEN ... AND), what is quoted untouched (every token kept in
  order), statements and comments, formatted twice = once, the five statements to start from.
- dbstudio `the_sql_tab_writes_with_the_tables_fields` (selftest `sql_tab`): the title, the
  first query, the fields listed; each button's statement exactly; Clear; two fields chosen and
  `<<` between SELECT and FROM; a double-click at the end; Format; Go runs the formatted query.

## 2026-11-30: a bamboo icon; the Structure tab's Execute and Cancel

### The icon

The owner chose it from drawings shown here: the white drum with the table overlapping its lower
right (as before), and in place of the sprout on top a bamboo sprig coming out of the drum's side
(a stem with a node, three long narrow leaves), on the red tile. `phai-dbstudio.ico` holds 15
sizes (16-256, PNG each, as before); 16-40 px are drawn simpler so they stay clear (no rings or
leaf midribs, a thicker stem, two wider leaves, bigger table cells). `art/make_icon.py` draws it
(Pillow, 8x then scaled down): `python art/make_icon.py phai-dbstudio.ico sheet.png` - the sheet
shows every size on white and on a dark taskbar.

### Execute and Cancel

The owner, stuck with a foreign key typed half-way (Save greyed, "needs as many referenced
columns as columns"): there should be Execute, or Cancel. Save is now **Execute** (it runs the
SQL shown under the grids; greyed while there is a mistake or nothing to run), and **Cancel**
throws the edits away - the design as the database has it, back in the grids - clickable whenever
anything was changed, a mistake too. Both sit at the bottom, under the SQL they run, with
what it will do beside them (the owner: at the top they did not say what they act on).

Tests: the structure scenario adds a foreign key with no columns of its own, checks Execute
greyed and Cancel clickable, renames a field, Cancel, and finds the foreign key gone, the field's
name back and both buttons greyed.

## 2026-11-30: Design off the toolbar; no flicker when a dialog closes (Phai Studio)

- The toolbar's Design is gone: it opened the Structure tab, so on that tab it did nothing to
  see (the owner). The Table menu's and right-click menus' item is "Structure" (Ctrl+D).
- Every window flickered when a dialog closed (Cancel, OK, X). phai-ui's `modal_loop` enabled
  the owner again only after the dialog was destroyed; DestroyWindow hides it first, Windows
  looks for a window to make active, skips the disabled owner and activates another program's -
  then the owner came to the front again. Now a subclass on the dialog enables the owner on the
  WM_WINDOWPOSCHANGING that hides it (and disables it again if it is shown again), whichever way
  it closes; print preview takes the same (`hold_owner`). The ask box and wait_for already
  enabled the owner first. Phai Studio after e702108; its test
  `a_modal_windows_owner_is_enabled_before_it_is_hidden` fails without the change.

## 2026-11-30: as SSMS (1): the SQL boxes are a code editor - colours, line numbers, completion

The owner, after the comparison with SQL Server Management Studio: make it all as SSMS. Item 1 of
the list (the order in "Next, as SSMS" below).

### What it does

The table's and the database's SQL tabs and the Query window are Phai Studio's code editor now
(phai-editor, the one Studio edits code in): SQL keywords, types and functions in their colours,
'strings', "names" / `names` / [names], `--` and `/* */` comments; line numbers; Ctrl+/ comments
lines with `--`. Completion as SSMS's IntelliSense: a word begun opens a list of SQL's keywords
and functions, the database's tables and views and their columns; after `table.` that table's
columns (its name in any case, quoted or not). Ctrl+Space opens it too.

### How (Phai Studio d2711b3)

- phai-form: a textarea's `language` (`text`, `sql`, `rust`, `css`, `toml`). A code language makes
  the generated code create phai-editor's editor in its place - still a `TextBox`, because the
  editor now answers what a Windows edit box answers (WM_GETTEXT / SETTEXT with CR LF,
  EM_GETSEL / SETSEL / REPLACESEL in UTF-16 places, EM_UNDO / CANUNDO, EM_SCROLLCARET), so the
  program's code, `win::text_of` and the tests' WM_SETTEXT / EM_SETSEL work as before. Framed as a
  text box. Studio (saving the form, or `--gen`) names `phai-editor` in the project's Cargo.toml.
- phai-editor: `Language::Sql`; `set_words`, `set_members` (completion with no language server);
  `set_language`, `set_framed`.
- dbstudio: `sql_words.rs` - a database's words (keywords, functions, tables, views, columns; at
  most 300 tables' columns read), kept per connection and database until the explorer is read
  again; given to the three boxes.

### Not done

- Aliases: after `c.` (FROM customer AS c) no columns - only a table's own name is known.
- The read-only SQL boxes (Structure's "The SQL it runs", the field page's) stay plain: the editor
  has no read-only mode yet.
- The web version of a form keeps a plain textarea for `language`.

### Tests

phai-editor: SQL tokens (`sql_keywords_names_strings_and_comments`), the edit-box messages
(`it_answers_as_an_edit_box`), its own words and a table's columns after `table.`
(`its_own_words_and_a_tables_columns`). phai-form: `a_textarea_with_a_language_is_a_code_editor`.
Studio: `a_library_is_named_once`. dbstudio: `sql_words::a_databases_tables_and_columns`; the SQL
tab's window test now runs on the editor (templates, `<<` at the caret, a double-click, Format,
Go) and passes unchanged.

### Next, as SSMS (the owner's word: all of it)

2. Results: several result sets, a Messages tab, results as text.
3. The execution plan (EXPLAIN QUERY PLAN).
4. Query history.
5. The explorer: indexes and triggers; Script as CREATE / DROP / SELECT / INSERT.
6. A database diagram (tables and their foreign keys).
7. Backup and restore.
What SSMS has that this engine has no part of (SQL Server Agent, replication, Always On, Profiler)
is not on the list.

## 2026-11-30: as SSMS (2): results statement by statement, Messages, results as text

### What it does

A script run on the table's SQL tab, the database's, or in the Query window shows what SSMS shows:
- each statement its own result set: the first with rows in the grid; with several, a list
  ("Result 2: 3 row(s) affected") chooses which;
- **Messages** under it: a line for each statement - `(1 row(s))`, `(3 row(s) affected)` - the
  error that stopped the script, and `Completed in 0.012 s`;
- **As text**: every set lined up as SSMS's Results to Text (headings, dashes, the rows, each column
  as wide as its widest value up to 60), in the grid's place;
- a statement that fails stops the script; what ran before it is kept and shown (a file's - a
  server's batch is all or nothing, as phai-data talks to it).

### How

- Phai Studio bdd6362: phai-data `Connection::query_sets` -> `Batch { sets, error }`; the file
  engines (SQLite built in, and phai-sql in dbstudio's engine.rs) run statement by statement
  (`FileSession::query_each`).
- Phai Studio, same commit: a control the program hid (`set_visible(false)`, `hide`) stayed hidden
  only until its tab page was shown again - the generated page code showed every control on it.
  Now phai-ui keeps two flags as window properties, hidden by the program and its page away, and
  shows a control only when neither holds (`set_held`, `show_on_page`; codegen uses them).
- dbstudio `results.rs`: Messages, the text, the list's lines, which set first; `Area` drives the
  controls. The forms got the list, "As text", the text box and Messages on both SQL tabs and in
  the Query window (now in its split's lower pane).

### Tests

phai-data `a_scripts_results_statement_by_statement`; phai-ui
`a_control_the_program_hid_stays_hidden_when_its_page_comes`; dbstudio `results` (Messages, text
lined up with Thai); the SQL tab's window test runs a four-statement script with an error third:
Messages exactly, two sets listed, the second chosen, As text with every set, another tab and back
(the text stays, the grid stays hidden), the grid back.

## 2026-11-30: as SSMS (3): Display Plan - servers' plans; the engine's waits as a patch

### What it does

A Plan button beside Go on both SQL tabs, Display Plan (Ctrl+L) in the Query window and in the
Table menu: the plan the database chooses for the query, without running it, as a tree in the
results grid (a step a row, indented, `└─`) and as text, Messages saying the query was not run.
- MySQL / MariaDB: `EXPLAIN FORMAT=TREE`; PostgreSQL: `EXPLAIN` - each line's depth from its
  indent (phai-data `Connection::plan`, Phai Studio f89e6a3).
- A phai-sql file: **not yet** - the Plan says "not supported yet: the phai-sql engine does not
  give a query's plan yet". The engine has no EXPLAIN QUERY PLAN (on its list since 11-28), and
  SQLite's own plan of the same file would be another engine's answer, so none is guessed.

### The engine's plan, as a patch (not applied)

The owner has another session working on the engine, and asked that it not be touched here
unless needed. A way for the engine to give its plan was written and tested, then taken back out
of the engine and kept as `phai-dbstudio/engine-query-plan.patch` (`git apply --check` passes on
2150811): `Database::query_plan(sql) -> Vec<PlanStep { depth, detail }>` - the engine's own
account of a SELECT from its compiled plan (SCAN t; SEARCH t USING [COVERING] INDEX ix (a=? AND
b>?); SEARCH t USING INTEGER PRIMARY KEY (rowid=?); LEFT-JOIN; subqueries, compounds, VALUES;
USE TEMP B-TREE FOR ORDER BY / GROUP BY / DISTINCT), and tests/plan.rs (3 tests, all passed). It
is an API, not the SQL statement: SQLite's EXPLAIN QUERY PLAN numbers its rows by its bytecode,
which this engine does not have, so that statement stays an error. When it goes in, dbstudio's
engine.rs `plan` becomes one line (`self.0.query_plan(sql)` mapped to (depth, detail)).

### Tests

phai-data `plans_become_steps_with_depths` (MySQL's tree, PostgreSQL's with details under a step,
SQLite's rows by their parents, and the built-in SQLite's real plan through `Connection::plan`);
dbstudio `results::a_plan_as_a_tree`; the SQL tab's window test asks for a file's plan and gets
"not supported yet".

## 2026-11-30: as SSMS (4): query history

Every script run (the table's and the database's SQL tabs, the Query window) is remembered in
`history.txt` beside the connections (when, where, how long, what came of it, the SQL; the latest
1000). History... beside Plan (and Ctrl+H in the Query window) opens the Query History window
(history_window.phf, made in Phai Studio's form format): the queries the latest first, found by
every word typed (in the SQL, where it ran, or its result), the one chosen shown whole in a code
editor below (it may be changed there before it is used); Use puts it back in the SQL box the
window was opened from, Open in a Query Window opens it in a new one on that connection; Delete,
Clear History... (asked first). Nothing in the engine.

Tests: dbstudio `history` (a line written and read back with tabs, line ends and backslashes;
found by words, the latest first; the first line); window test `queries_run_are_remembered`: two
queries run, History lists both (the latest first), found by "id = 3", Use, the SQL box has it.

## 2026-11-30, morning: Gemini's second speed branch (speed-agy1) checked, fixed, merged

### What Gemini did

In D:\Project.Rust\phai-sql-agy1, branch `speed-agy1`, from f71c836 (taken here as
refs/agy/speed-agy1; fixed on claude/agy1-fixes):
- 6ff2ee7, writing: a kept plan for single-row INSERT (`FastInsertPlan`, literals and
  parameters only, no triggers / AUTOINCREMENT / generated columns / upsert / RETURNING) that
  appends at the right edge of the table in O(1) (`AppendHint`); CREATE INDEX sorts its keys
  before it writes them; 4-byte varints inline; the page cache is Clock (second chance) instead
  of FIFO; read-ahead 64 pages (16 before); a spill writes runs of pages as one write; the WAL's
  little-endian checksum unrolled.
- 050ef0b: DELETE in one pass over the leaves (`delete_fast_compiled`) with index changes batched
  1.5 MB at a time instead of a RowList of every row; kept plans for UPDATE and DELETE
  (`FastUpdatePlan`, `FastDeletePlan`, keyed by SQL text and schema cookie); the checkpoint skips
  the WAL's sync when this connection's commit already synced those frames (never while a crash
  test is armed); `begin_write` returns at once when the lock is already held.
- cfaff8d, reading: leaf scans that look at the record's bytes (`for_each_table_row`), WHERE
  comparisons and LIKE '%x%'-shaped patterns (no `_`, no ESCAPE) checked on the raw bytes
  (`RawPred`) when no affinity is applied and the column has no DEFAULT, count/sum/avg fused
  into the scan, GROUP BY through a hash table (`GroupHashTable`: 5 = 5.0, -0.0 = 0, NOCASE,
  RTRIM; not for COLLATE THAI), ORDER BY ... LIMIT N filtering on the first key before a row is
  built; tests/speed_agy1.rs (differential tests of all of it).

### What was wrong, and fixed (aec5ae4)

- **A kept plan was chosen before the write lock.** `try_run_cached_dml` compared the schema
  cookie this connection last saw, then `begin_write` noticed another program's commit and read
  the new schema, but the old plan ran anyway with the old root page. Shown by a new test
  (`cached_plans_see_another_programs_schema_change`): SQLite drops `t`, creates `u` (which gets
  `t`'s freed root page) and a new `t`; phai-sql's next run of the same INSERT went into `u`,
  silently. Now both the cached path and the compile path take the lock first (check_writable,
  begin_write, as run_one does) and drop a plan whose cookie moved. Passes for INSERT, UPDATE,
  DELETE.
- **The journal was flushed once where SQLite flushes twice.** Gemini wrote the record count as
  -1 and dropped the second sync of each spill, citing fileformat2. SQLite's pager.c
  (writeJournalHdr, syncJournal) uses -1 only with synchronous=OFF, a MEMORY journal or a disk
  that promises SAFE_APPEND; otherwise the header goes in after the records are on the disk. With
  one flush, a record torn by a power cut could pass the journal's checksum (it samples every
  200th byte) and be played back over a page the database still held intact. Now:
  - `journal::write` (each commit, and a spill's first part) writes the header with the magic
    number and count zero, the records, flushes, then the magic and count, flushes: as SQLite.
    This was also how main differed before Gemini (one write, one flush): fixed too. It costs a
    second flush per rollback-mode commit, as SQLite pays.
  - `Writer::append` (later spills): records flushed, then the count raised and flushed (as
    before Gemini).
  - `is_hot` is SQLite's hasHotJournal rule: a non-zero first byte. A journal whose header was
    never written (zeros) is not hot and stays, as SQLite leaves it; one whose header was cut
    off part way is hot, and `play_back` finds no magic number, plays nothing and it is deleted,
    as pager_playback does (readJournalHdr's SQLITE_DONE). tests/crash_encrypted.rs now allows a
    journal left behind only if its first 12 bytes are zero.
- **speed_agy1's safe-mode test had never run:** it used `PRAGMA phai_safe_mode`, which doesn't
  exist (Unsupported). Now `PRAGMA phai_safe = on`, `set_safe_mode(false)`, and both statements
  run once first so their plans are kept when safe mode refuses them.

Looked at and right: the checkpoint's skipped sync (a WAL commit here always syncs), the Clock
cache, the 4-byte varint, the raw comparisons' guards (no affinity, no DEFAULT), the hash GROUP
BY's equality.

### Not done

- Speed after the fixes not measured yet (next).
- The raw LIKE and the flat VM run SQLite's built-ins even when a program has registered its own
  function of that name (like(), lower(), length()...): SQLite would call the program's. Noted
  on 2026-11-29 for the flat VM; the raw LIKE adds one more.
- A non-hot leftover journal is opened on each read lock (to look at its first byte) until the
  next transaction writes over it; SQLite does the same look.

### Tests

The whole suite (40 test binaries) ok; every crash test (16 files with power cuts or journals)
ok; the 10-minute soak ok (rollback and WAL, integrity_check ok); 16 transcripts of random
UPDATEs (24,000 statements after 6,400 inserts, plain, CHECK, STRICT and UNIQUE tables) are
byte for byte the same as main's (f71c836's engine); sqllogictest 622 of 622 files clean (5,729,093 queries, 0 wrong).

## 2026-11-30, late morning: speed after the merge, against SQLite and MySQL

Measured on main at 5803e9d with the machine idle (every other session stopped; a loop checked
every 20 s that no build or test ran). docs/facts.md has the tables and their limits.

- Reads, 10M rows (`bench_db`, 3 runs): phai-sql 0.3-0.6x SQLite's time on every query; sum/avg,
  scans without an index, GROUP BY and ORDER BY ... LIMIT went from about even to 0.3-0.6x.
- Writes, 10M rows, 8 MB cache each, one side at a time: insert 0.85x, update a tenth 0.39x,
  delete a tenth 0.26x; peak RAM 51 MB (102 MB before; SQLite 15 MB). SQLite's own insert was
  twice this morning's time, so 3M rows were run again alternating (SQLite, ours, SQLite, ours):
  0.78 / 0.57 / 0.32, the two pairs within 0.5% of each other. Both sides in one process
  (`bench_write 3000000`): SQLite's integrity_check of our file ok, rows right, our file 6%
  larger, so not faster by writing less. Why insert is faster now is not profiled part by part
  (likely AppendHint, the Clock cache keeping the index's upper pages, spills written in runs).
- Through the server, PHP mysqli, 100,000 rows: phai-dbserver ahead of MySQL 8.0.27 everywhere but
  lookups by id (even): UPDATE every row 0.041 s against 0.795 s, DELETE half 0.082 s against
  0.418 s, GROUP BY x5 0.094 s against 0.341 s. The script is kept now: docs/bench-mysql/run.sh
  (bench.php), MySQL as an instance of its own on port 3310 with its data in BENCH_DIR; the
  owner's MySQL on 3306 is not touched. phai-dbserver has no DROP DATABASE (refused clearly), so
  each round makes a new database.

Not done: WAL mode and other table shapes not measured; many writers at once against MySQL not
measured; one run of each set, so not for the website yet.

## 2026-11-30, afternoon: as SSMS (5): indexes and triggers in the explorer, Script Table as

### What it does

- Under each table in the explorer, after its fields: **Indexes (n)** with each index (its columns,
  "unique") and **Triggers (n)** with each trigger, as SSMS's folders; a folder is there only when
  the table has some. An index chosen shows the table's Structure tab (where its indexes are).
- The explorer's menu: **Script Table as** > CREATE / DROP / DROP And CREATE / SELECT / INSERT /
  UPDATE / DELETE To New Query, each opening a Query window with the script. On an index or a
  trigger: **Script as CREATE To New Query** and **Delete...** (asked first). Each item is offered
  only where it fits (the menu's `opening` event).
- What the scripts are, as SSMS writes them: CREATE is the table and then its indexes and
  triggers - a file's statements as they were written (sqlite_master), MySQL's SHOW CREATE TABLE
  (indexes and foreign keys in it) and its triggers, PostgreSQL's design (columns, defaults,
  identity, primary and foreign keys) with pg_get_indexdef and pg_get_triggerdef; a view's CREATE
  VIEW. INSERT and UPDATE are templates: `<name, TYPE>` where each value goes and
  `WHERE <search condition>`, so they do not run until written (an identity column, and SQLite's
  lone INTEGER PRIMARY KEY, left out of INSERT as SSMS leaves an identity out).

### How

- Phai Studio: phai-data `script.rs` (`triggers`, `index_script`, `drop_index_script`,
  `drop_trigger_script`, `create_script`, `drop_script`, `drop_create_script`, `select_script`,
  `insert_script`, `update_script`, `delete_script`); phai-ui's glyphs INDEX and TRIGGER;
  `popup::answer` - a test's menu answer (PHAI_MENU_ANSWERS) chooses only what a person could:
  an item the program hid or greyed is not there.
- dbstudio: `Item::Part` (the folders, an index, a trigger) in main_window.rs; the menu items and
  `explorer_menu_opening` in main_window.phf, its code written again by `phai-studio --gen`.

### Not done

- MySQL triggers with BEGIN ... END are scripted as one statement; the Query window sends a
  script to a server as it is, so it runs, but `mysql` the client would need DELIMITER.
- PostgreSQL's CREATE leaves out CHECK constraints and comments (the design holds neither).
- Script as ALTER, and scripting to a file or the clipboard (SSMS's other targets), are not here.

### Tests

phai-data `templates_in_ssms_shape`, `a_sqlite_table_scripted_and_made_again` (a table with an
index and a trigger scripted; DROP And CREATE run: the index and the trigger are back and the
trigger works; a template does not run); phai-ui `an_answer_is_only_what_a_person_could_choose`;
window test `a_table_scripted_and_its_indexes_and_triggers` (the folders in the explorer; the
index's item not offered on a table; CREATE with the index and trigger; INSERT without the key;
the index's own CREATE; the trigger deleted, integrity_check ok). dbstudio 28 unit and 21 window
tests ok.

## 2026-11-30, noon: the server is phai-sql-server (PhaiSQL Server); three databases side by side

### The name (the owner's word)

- The program is `phai-sql-server` (src/bin/phai-sql-server.rs, was phai-dbserver.rs); people see
  it as **PhaiSQL Server**, the engine as **PhaiSQL** (one word, as MySQL / PostgreSQL; never "Phai
  SQL Server", which reads as Microsoft's). File and command names stay lower case.
- `phai-sql-server --version` (or -V): `PhaiSQL Server 0.1.0 (phai-sql-server; MySQL protocol,
  reported as 8.0.27-PhaiSQL-0.1.0)`. The version is Cargo.toml's (`server::PRODUCT_VERSION`); the
  string clients see is `server::VERSION` = "8.0.27-PhaiSQL-" + that (was "8.0.27-phai-sql-0.1"):
  clients still read 8.0.27 first and pick their syntax by it. The start-up line names it too.
- Every mention outside HANDOFF changed (CLAUDE.md, blueprint, facts, docs/bench-mysql, fuzz,
  server comments, tests/server.rs, phai-dbstudio's accounts test). Older HANDOFF sections keep the
  old name as history. An old target/release/phai-dbserver.exe may still be there from earlier
  builds: anything that starts it by that name (the phpMyAdmin set-up on 3307) needs the new name.
- Tests: tests/server.rs 6/6 with the real mysql, mysqldump, PHP mysqli/PDO, phpMyAdmin and TLS;
  the library's unit tests 43/43; phai-dbstudio `accounts_on_phai_sql_server` ok.

### SQLite, phai-sql, PhaiSQL Server and MySQL on the same work

docs/compare-3-databases.md (Thai). examples/bench_same_work.rs runs docs/bench-mysql/bench.php's
work (100,000 rows) in-process on SQLite 3.54.1 or phai-sql, rollback journal or `--wal` (the
server opens every new database in WAL mode, src/server/session.rs). All four in one sitting on
the idle machine. In short: phai-sql ahead of SQLite on writes and aggregates both modes; PhaiSQL
Server ahead of MySQL everywhere but id lookups (even).

### Found, not done

- **(Fixed the same afternoon: see "speed after review step 1" below.)** **Point lookups in WAL mode, embedded: SQLite is 2.9x faster** (20,000 lookups by id: 0.119 s
  against 0.340 s; about 6 against 17 microseconds each; by index 1.15x). In rollback mode phai-sql
  is ahead (0.847 against 1.297 s), so the cost is in starting a WAL read per statement
  (wal_begin_read / the wal-index), not in the B-tree. The next speed item.
- Embedded RAM is higher than SQLite's (45 against 31 MB at 100,000 rows in WAL mode).

## 2026-11-30, afternoon: as SSMS (6): the database diagram

### What it does

View > Database Diagram (Ctrl+G; Diagram on the toolbar; the explorer's menu) opens the chosen
database's diagram in a window of its own (diagram_window.phf), as SSMS's Database Diagrams:
each table a box - its name, its columns with their types, a key beside the primary key's, a link
beside a foreign key's - and a line from each foreign key's column to the column it refers to, a
crow's foot at the referring end (many) and a bar at the other (one). Laid out by how the tables
refer to each other: a table that refers to no other at the left, each other one right of those
it refers to and near them, a layer taller than 1400 px going on in another column, tables no
foreign key touches at the right. Lines leaving a table across one gap are spread apart; boxes
one above the other are joined round their right; a key to its own table loops on the right.
A box is dragged with the mouse (it comes on top; the line follows); dragging the space around
moves the view, so does the wheel (Shift: across). Arrange Tables lays them out again; Save as
Picture... writes the whole diagram to a PNG. Views are not drawn (they have no keys); at most 300
tables, the rest said to be left out.

### How

- Phai Studio, phai-ui: `PaintEventArgs::draw_rect`, `text_size` / `text_size_bold`,
  `draw_text_bold`, `draw_glyph`; `paint::picture` draws into memory without a window (RGBA) and
  `shot::save_png` writes it; `Control::set_capture` / `capture` (WinForms' Capture), not taken
  while a test drives the program quietly. docs/phaiform.md has them.
- dbstudio: `diagram.rs` (the model read from phai-data's table designs, measuring, layout,
  hit-testing, routing, drawing) and `diagram_window.rs`.

### Not done

- Where boxes were moved is not remembered (SSMS keeps a diagram in the database); no scroll bars
  (the view is dragged); no zoom; tables are not added to or taken from a diagram, nor keys made
  by drawing a line.

### Tests

dbstudio `tables_left_of_those_that_refer_to_them` (layers, no two boxes overlapping, the tables
no key touches at the right), `a_box_found_dragged_over_and_lines_routed` (hit-testing, raising,
the routes across, round, and to itself), `drawn_where_the_boxes_are` (drawn in memory with the
real font; `PHAI_SHOT=<file.png>` keeps the picture to look at); phai-ui `drawn_on_a_picture_in_memory`;
window test `a_database_diagram_drawn_dragged_and_saved` (two tables and their key; a box chosen
and dragged, the space around clicked, saved as a PNG, laid out again). dbstudio 31 unit and 22
window tests ok, clippy clean; phai-ui 84 ok.

Also fixed: the window test `queries_run_are_remembered` failed once in the whole suite - two
queries can say the same words to the hundredth of a second, and it waited for the words to
change; the words are cleared before each query now.

## 2026-11-30, afternoon: as SSMS (7): back up and restore a file - the list done

### What it does

File > Back Up... and Restore... (and on the explorer's menu), as SSMS's Back Up and Restore
Database, for a phai-sql file:

- **Back Up**: the file as it is at one moment copied into a new file (`shop-20261130-1530.bak`
  offered), with phai-sql's `Database::backup_to` (page by page, a WAL's changes in it, encrypted
  with the same key); its key slots (`-keys`) beside the copy, so the same people open it; the
  copy then opened and checked (integrity_check) and its tables counted.
- **Restore**: asked first; the backup checked (it must open with the connection's password and
  be whole); refused while the file, its -wal or its journal is open in any program (Windows
  lets a file be opened with no sharing only when no one else has it); the file as it is now is
  kept beside it (`shop.before-restore-20261130-1530.phdb`, with its -wal, -shm, -journal and
  -keys, so an old WAL is never played over the restored file), then the backup copied in its
  place (written beside first, then renamed: the file is not touched until the copy is whole).
- A server is refused with a word: its backup is its own tool's (mysqldump, pg_dump); Export as
  SQL writes its tables and rows but not its views, triggers or routines, and does not order its
  foreign keys, so it is not called a backup here.

### Not done

- Restore through the engine's pager while others have the file open: ENGINE-NEEDS.md item 2.
- Servers' backup and restore; SSMS's differential and log backups, backup sets in one file,
  and a schedule (SQL Server Agent) have no part here.

### Tests

dbstudio `a_plain_file_backed_up_and_restored` and `an_encrypted_file_backed_up_and_restored`
(WAL mode: backed up, changed, refused while a program holds the file, restored: the rows as
backed up, the changed file kept with its WAL; plain files checked by SQLite itself, encrypted
ones by phai-sql and opened only with the password), `a_server_is_refused_with_a_word`; window
test `a_file_backed_up_and_restored` (backed up, rows deleted on the SQL tab, restored, the rows
back, the file from before the restore kept, all three whole for SQLite). dbstudio 34 unit and 23
window tests ok, clippy clean.

### The SSMS list

Items 1-7 of "Next, as SSMS" are done (1-4 this morning, 5-7 this afternoon). What waits on the
engine is in phai-dbstudio/ENGINE-NEEDS.md: the query plan (a patch, still applying to d2ca29b),
a restore into an open file.

## 2026-11-30, afternoon: review step 1 (Fable 5.2 on Gemini's fast paths) and its fixes

The owner wants the source reviewed a step at a time, to spare the weekly limit. Step 1: one
Fable 5.2 reviewer, read-only, over `git diff f71c836 cfaff8d -- src/sql/dml.rs src/sql/exec.rs
src/sql/func.rs src/file/btree.rs`, each finding confirmed with examples/ask.exe or the server.
It cost 282k tokens (weekly all models 12% -> 14%, Fable 0% -> 3%). Every finding below was
shown by a test first (tests/review_fixes.rs, each statement run alone so the kept plans and fast
paths are the ones taken), then fixed.

### Fixed

- **File corruption: AppendHint stale inside a transaction** (src/file/write.rs,
  `max_rowid_hinted`, `append_row_hinted`). A kept INSERT plan remembered the table's last rowid
  while `pager.shape()` held; other statements change the last leaf in place without moving the
  shape (another INSERT's plan, a multi-row INSERT, INSERT ... SELECT, a DELETE, ROLLBACK TO), so
  `I; I; INSERT ... rowid 100; I` wrote rowid 3 after 100 (integrity_check: out of order) or
  duplicates. Now the last key is read from the leaf (resident: cheap) every time, and the in-place
  append checks the rowid against the leaf's real last key; the shape still says the leaf is the
  last one.
- **File corruption: one-pass DELETE left index entries** (src/sql/exec.rs, `eval_delete_row`).
  With an index holding the INTEGER PRIMARY KEY column and a WHERE that reads only the rowid (or
  is constant), the early return came before the rowid slots were set, so the index keys were the
  previous row's. The slots are set first now.
- **GROUP BY values from the group's first row**, as SQLite gives bare columns (measured: `(1,'x'),
  (1.0,'y')` grouped by a gives `1 | 'x'`; typeof, ORDER BY and expressions over the key alike),
  the min()/max() row when there is one. phai-sql kept the last row (`rep_now`). Pre-existing.
- `SELECT b, count(*) FROM t` gave NULL for b: the count-only shortcuts (`count_only`,
  `count_seek`) read no row. They are skipped when the result reads a bare column.
- `sum()` of text that isn't all a number, or of a blob, is a real (`sum('x')` 0.0), as
  sqlite3_value_numeric_type makes it; text that is a number still sums as that number.
- `substr()` as SQLite 3.54.1's substrFunc, in all three copies (func::substr, func::call_ref, the
  flat VM's FlatOp::Substr): the old arithmetic (a negated length) gave '' for
  `substr('hello', -9223372036854775808)` (SQLite: 'hell'). A grid test of 12 starts x 10 lengths
  over text, Thai, a blob and '' runs every path.
- LIKE and GLOB end both strings at a NUL character, as SQLite's C strings do (`func::until_nul`;
  the raw LIKE too).
- `INSERT INTO t(rowid, oid, ...)`: the last rowid name gives the rowid (SQLite sets ipkColumn
  each time); an ordinary column named twice keeps its first value, as before.
- `UPDATE ... SET rowid = ...` on a table without an INTEGER PRIMARY KEY said "no such column:
  rowid"; it is refused clearly now (Unsupported). SQLite does it; doing it here needs UPDATE to
  move a row to a new rowid without an alias column. Not done.

### Found, not done

- SQLite moves HAVING terms that read only GROUP BY columns into WHERE (havingToWhere), which
  shows in odd cases: `GROUP BY a HAVING typeof(a) = 'integer'` over 1 and 1.0 gives two groups
  of 1 in SQLite, one group of 2 here.
- `PRAGMA integrity_check` inside an open transaction after overflow pages were freed says "Page
  N: never used"; SQLite says ok; ok after COMMIT.
- Fable's unconfirmed suspicions (not run): an UPDATE moving a rowid in the last leaf inside a
  transaction (covered by the fix above, which no longer trusts the remembered key); parameters
  missing from FastInsertPlan read as NULL; STRICT checks' order on the fast INSERT; NOCASE/RTRIM
  unique indexes on the fast path.
- Fable's speed ideas, not measured: key single-row INSERT plans by table and columns rather than
  SQL text (literal SQL and imports compile a plan per row and wipe the map at 256); hash GROUP BY
  on plain columns without copying keys into slots; LIKE '%x%' scanning for the first byte first.

### Tests

tests/review_fixes.rs (5 tests; the first four were run and failed before the fixes); the whole suite (41 test
binaries) ok; sqllogictest 622/622 clean; the 10-minute soak ok (rollback and WAL, integrity_check ok).

### Next review steps (the owner decides each, by the weekly limit)

2. The storage code Gemini changed (pager, wal, write, btree: ~800 lines). 3. The server
(security). 4-5. General SQL and encryption.

## 2026-11-30, evening: phai-sql-server on Linux - commits, a unix socket, a statement's cost

Measured in the VirtualBox VM "Phai-Server-Test" (Alpine 3.24, 1 CPU, ext4), the same PHP mysqli
work as docs/bench-mysql/bench.php beside the appliance's MariaDB 11.8 (unix socket). The host
was shared with other builds: read the columns of one run against each other, not the seconds.

### What was done

- **A commit flushes with fdatasync on Linux** (src/storage.rs `FileStorage::sync`: `sync_data`
  on Linux and Android, `sync_all` elsewhere as before). The count was already SQLite's: one
  flush of the WAL per commit at synchronous=FULL (wal.c `sqlite3WalFrames`), no more. The call
  was not: SQLite's os_unix.c `full_fsync` calls `fdatasync()` on Linux, which is `fsync()` only
  in a build without HAVE_FDATASYNC (the bundled referee is one; a distribution's SQLite is
  not). fdatasync flushes the data and the file's size, all that reading it back needs; fsync
  also flushes the timestamps, and on ext4 that is a journal commit of its own at every commit
  into a WAL already of its size. Measured in the VM with a 20-line program (300 writes of 4,120
  bytes, a flush after each): over a file already that long, fsync 9.4-10.9 ms, fdatasync
  4.6-4.9 ms; appending, 9-11 ms either way. MariaDB's redo log is preallocated and flushed the
  second way.
- **`--socket <path>`** (src/server/mod.rs, session.rs, src/bin/phai-sql-server.rs;
  `Config::socket`): a unix socket beside `--listen`, both served. A socket left by a server
  that stopped is removed first; a file that is not a socket, or a socket a server still
  answers on, is an error. Mode 0777 as MySQL's (the password decides). The peer counts as
  `localhost`. In caching_sha2_password's full authentication the password comes as it does
  inside TLS (MySQL's clients treat a socket as a secure transport and send it so); a client
  that asks for the public key instead still gets it. On Windows `--socket` is refused with a
  word.
- **A statement's cost** (measured with the server's own CPU time and /proc/<pid>/io):
  - a command packet is read in one call, not two (src/server/proto.rs `Conn::read_ahead`,
    after the login only: before it the connection may still become TLS);
  - a SELECT's column origins are kept by its text and the schema cookie, as the engine keeps
    its plans (session.rs `with_origins`); they were worked out from the schema at every
    execute (172 us each on Windows, more than the query);
  - a SELECT is parsed once for the "no table" and ONLY_FULL_GROUP_BY checks, not twice;
  - a SELECT runs inside the read it was described under (`Database::describe_reading`), not
    in a second read: file reads per id lookup 4 -> 2.
  What a client receives is unchanged.

### The VM, one run, seconds (best of 3 rounds)

| task | before, TCP | now, TCP | now, socket | MariaDB, socket |
|---|---:|---:|---:|---:|
| insert in one transaction (100k executes) | 24.83 | 15.61 | 11.97 | 8.93 |
| 500 single-row commits | 5.23 | 2.16 | 2.14 | 1.65 |
| 20,000 lookups by id | 2.91 | 2.16 | 1.41 | 2.14 |
| 5,000 lookups by index | 0.83 | 0.47 | 0.38 | 0.84 |
| count, sum, avg x5 | 0.064 | 0.052 | 0.049 | 0.319 |
| GROUP BY x5 | 0.39 | 0.47 | 0.40 | 1.15 |
| read every row | 0.43 | 0.43 | 0.30 | 0.21 |
| UPDATE every row | 0.40 | 0.42 | 0.45 | 0.95 |
| DELETE half | 0.22 | 0.26 | 0.23 | 0.63 |

Peak memory 24.3 MB. An earlier run the same hour: before 18.6 / 4.5 / 3.3, MariaDB 8.1 / 1.65 /
1.72 for the first three rows; the insert row moves most with the host's load.

### Not done, and why

- **The prepared insert is still behind MariaDB** (about 120 us against 85 an execute). No file
  is touched per execute (5 reads, 6 writes for 20,000 of them); the server's CPU is about 30 us
  user and 30 us system an execute, the system part being the two socket calls and the switch
  to the client on one CPU. Where the 30 us of user time go was not found: the VM has no
  profiler, and nothing was installed.
- **A commit is 4.3 ms against MariaDB's 3.3**: one fdatasync of the WAL each; the rest of the
  difference was not looked into.
- **Read every row** is behind (0.30 against 0.21 s): not looked into.
- A WAL read still reads the wal-index header with a read call (2 per lookup); SQLite maps it.
- SQLite also flushes the directory after it creates a journal or a WAL (os_unix.c
  UNIXFILE_DIRSYNC); whether phai-sql does was not checked here (journal.rs was another
  session's).
- docs/facts.md does not carry these numbers yet: one VM run on a busy host.

### Tests

- `cargo test --offline --release` on Windows: all 39 test programs ok (tests/server.rs with the
  real mysql, mysqldump and PHP clients).
- tests/server_socket.rs (unix only): the socket's rules (a plain file kept, a stale socket
  replaced, a second server refused), a wrong password refused as from 'localhost', a login by
  the full authentication, a query answered. Built for musl by hand and run in the VM: ok
  (cargo can't build the dev-dependencies' C code for Linux on this machine).
- In the VM the whole bench.php through the socket, three rounds, with PHP 8.5's mysqli.
- No soak: wal.rs, pager.rs, write.rs and autovac.rs were not touched, and on Windows `sync` is
  what it was. sqllogictest not run: no SQL behaviour changed.

## 2026-11-30, evening: review step 2 (Fable 5.2 on the storage code) and its fixes

A Fable 5.2 reviewer read `git diff f71c836 3da6f2c` over src/file and src/storage.rs, src/database.rs
against sqlite3.c (pager.c, wal.c, os_win.c); 184k tokens. Today's changes (Clock cache, read-ahead,
original_page, spill runs, the journal order, is_hot, the -shm view, len by seek, begin_write's early
return, AppendHint, one-pass DELETE) showed no new way to corrupt a file. Four older bugs:

### Fixed (9901c5a; tests/journal_sqlite.rs, journals made by SQLite: each test fails on the old code)

- **Only a journal's first part was played back** (journal.rs `play_back`). SQLite writes a new
  header at the next sector boundary after every spill (pagerStress, syncJournal, writeJournalHdr)
  and pager_playback reads header after header to the end. phai-sql played the first part, cut the
  file and deleted the journal: the pages SQLite had spilled under later headers kept their
  uncommitted content. Now part after part, each with its own count and checksum start; a part
  without its magic number, a bad checksum, page 0 or the lock page ends it (SQLITE_DONE).
- **A super-journal that is gone** (a SQLite commit over ATTACHed files, killed after the super-
  journal was deleted) means the transaction committed: nothing is played (readSuperJournal,
  pagerIsSuperJrnlName's "-mj" + nine hex digits). phai-sql played the child journal back.
- **A hot journal whose count is 0 plays nothing** (only the cut to the old size); counting by the
  file's length is for this connection's own journal (`hot: false`), as pager_playback's !isHot.
- **Our own journal across spills is written in parts too** (`Writer::append`): a new header per
  spill, magic and count zero until its records are flushed; the count of a header that guards pages
  already in the file is never written again (a torn write of it could have hidden them).
- **Leaving WAL mode from a stale view** (database.rs `to_rollback`): after the checkpoint it wrote
  this connection's cached page 1 and cut the file to its old page count, losing another program's
  commit. It now reads the header, page count and cache from the file under the lock first, as
  sqlite3PagerSetJournalMode -> sqlite3PagerSharedLock does.

Also: `journal::write` no longer empties a file create_truncated just made, nor reads back the
checksum start it chose (two system calls a journaled commit).

### Not done (from the review)

- The WAL sync skip and the batched frame write run a frame at a time under the crash harness, so
  the production paths aren't cut by the crash tests (no hole found by reading).
- On Unix a second connection in one process can take the DMS lock exclusively (fcntl locks are per
  process) and clear a live -shm. Old; not the Windows path.
- Speed: the checkpoint reads one frame per call (runs could be read at once).

### Merged with Fable's Linux work (716da47)

Its branch started from 595a359; the merge kept both sides of storage.rs (the -shm view and `len` by
seek here, fdatasync on Linux there) and Fable's bench.php (BENCH_HOST and BENCH_SOCKET). After the
merge: the whole suite (44 test binaries) ok, sqllogictest 622/622 clean, the 10-minute soak
ok (rollback and WAL, integrity_check ok).

### The models compared (the owner asked)

Gemini 4 Carbon's two speed rounds gave the large gains (UPDATE, DELETE, the read side) but left
three ways to corrupt a file and a test that never ran; Fable 5.2's two reviews found six real bugs
(its own confirmed findings all failed as tests) and its Linux work found the true cause (fsync where
SQLite calls fdatasync) and said what it had not tested. Use: one writes, Fable reviews before a merge.

## 2026-11-30, night: a query's plan in the engine (Display Plan for a phai-sql file)

The owner's word, once the engine was free again (1128652): dbstudio's ENGINE-NEEDS item 1 put in.

**What was done**
- `Database::query_plan(sql) -> Result<Vec<PlanStep { depth, detail }>>` (src/database.rs),
  `pub use sql::exec::PlanStep` (src/lib.rs), and `describe` on `SelPlan` / `CorePlan` / `Level`
  with `plan_of` (src/sql/exec.rs, beside `compile_select`): the compiled plan's choice for each
  table in SQLite's EXPLAIN QUERY PLAN words - SCAN t; SEARCH t USING [COVERING] INDEX ix (a=? AND
  b>?); SEARCH t USING INTEGER PRIMARY KEY (rowid=?); LEFT-JOIN; subqueries, recursive CTEs,
  table-valued functions, compounds (COMPOUND QUERY, LEFT-MOST SUBQUERY, UNION USING TEMP
  B-TREE...), VALUES (SCAN n CONSTANT ROWS), USE TEMP B-TREE FOR ORDER BY / GROUP BY / DISTINCT.
- An AI's or a guest's connection: the SELECT goes through `guard::check_select` first, as
  `query_each` does - what it may not run, it may not plan (the same error).
- Phai Database Studio's Display Plan (SQL tab, Query window) shows it for a phai-sql file
  (phai-dbstudio/src/engine.rs `plan`); before, it said "not supported yet".
- The old engine-query-plan.patch is gone. It had stopped applying only because the engine's files
  have CRLF line ends and the patch LF; the code it hooked into (Access, Level, CorePlan) had not
  changed with the speed work.

**As SQLite does it**: SQLite's EXPLAIN QUERY PLAN is a statement whose rows are numbered by its
bytecode (`id`, `parent`). This engine has no bytecode, so the statement stays refused and the plan
is an API - the words the same where they say the same thing.

**Not done**: UPDATE / DELETE's plans (their WHERE uses the same access choice, by another path);
subqueries inside expressions. The fast paths for count(*) and plain aggregates over one table
read the rows the plan names (SCAN t), only faster, so the plan stays true for them.

**Tests**: tests/plan.rs (4: each access, joins/sorts/compounds, only SELECT, a restricted
connection). The whole suite ok (46 test binaries). Phai Database Studio: 34 unit and 23 window
tests ok (the SQL tab's scenario checks `SEARCH customer USING INTEGER PRIMARY KEY (rowid=?)` and
a DELETE refused with "SELECT only"); clippy clean. No soak: wal.rs, pager.rs and the B-tree writer
are untouched. dbstudio never named the server `phai-dbserver`; only examples/bench_same_work.rs's
comments and old HANDOFF sections still do.

## 2026-11-30, night: Phai Database Studio - Tools > Options, as SSMS's; the SQL box framed

The owner asked for a border round the SQL box, then for a Tools menu with Options "to adjust
things like the font, just as SSMS".

**The SQL box's border**: phai-editor drew a frame, but in the theme's --border (#d4d4d4), which
can't be seen on white, and inside the client area (the scroll bar outside it). Now (Phai Studio
2de79ac) the frame is outside the client area, round the scroll bars, in the grey Windows draws
round an edit box (#7a7a7a, as the Fields and Messages boxes beside it), and the theme's edit:focus
colour while it has the keyboard. Checked by a picture of the SQL tab (selftest sql_tab, PHAI_SHOT).

**Tools > Options** (options.rs, options_window.phf/.rs; T&ools menu after View, as SSMS's): a
tree on the left, a page on the right, OK / Cancel / Reset All. Settings are kept in settings.txt
as `option.<name> = value`. Each is applied as soon as OK is pressed:
- Environment > General: the language, English or Thai. The menus, tabs and explorer change at
  once (relabel); `--thai` on the command line still shows Thai for that run.
- Environment > Fonts and Colors: "Show settings for" Text Editor (the SQL boxes, through
  phai-editor's prefs and font size), Grid Results (the results' grids, Browse, Search, Edit
  Rows; WM_SETFONT) and Text Results (results as text and Messages). Each has a font, a size and a
  sample.
- Text Editor > SQL: line numbers, the matching bracket, tab size, insert spaces or keep tabs.
- Query Execution: the rows a result keeps (SET ROWCOUNT, phai-data result_rows; 1000 as before).
  The execution time-out stops a statement on a phai-sql file (the engine's set_time_limit). It
  doesn't set a server's timeout; the page says so.
- Query Results: results to the grid or to text first; a sound when a query is done; the grid's
  copy with its headings; Results to Text's output format (aligned, comma, tab, space), headings
  on or off, the most characters per column (60 as before).
- Object Explorer > Commands: Select Top <n> Rows (its menu item says the number), Edit Top <n>
  Rows (Binding::load_top), rows on a page of Browse.

The defaults are how the program looked before, so nothing changes until someone changes it. What
Phai Studio gained for it (a8a679f): tabs `tab_strip = false`, `ui.set_item_text`,
`win::font_names` / `font_face`, phai-data's result_rows / table_rows_top / Binding::load_top.

**Not done**: an open Query window takes new fonts and its language when it is next opened (the
SQL box's font follows at once); colours (SSMS's Fonts and Colors also sets them) and a dark theme;
SSMS's batch separator, script options and designer options (nothing here acts on them yet).

**Found**: the window tests checked only the program's exit code, so a program that ended before
its scenario finished still passed. Every scenario now prints "selftest <name>: done" at its end,
and tests/windows.rs requires it; all 24 scenarios do. (I first blamed phai-ui's shot::save for
the early exit. That was wrong, and it is corrected in the next section: the scenario's picture
used PHAI_SHOT, a variable phai-ui already uses.)

**Tests**: options::tests::kept_and_read_back; results::tests::results_as_text_as_options_say;
window test options_are_chosen_taken_and_kept (a page found by the tree; Thai, results to comma
text, 2 rows kept, Select Top 7, the grid in Consolas: the Thai menus, "เลือก 7 แถวแรก", the grid's
font, the query's text with 2 rows of 3, settings.txt; Options again shows them, Reset All then
Cancel changes nothing); phai-data a_tables_first_rows_as_many_as_asked. dbstudio: 36 unit and 24
window tests, clippy clean; phai-ui 84, phai-form 57, phai-editor 54, phai-data 27.

## 2026-11-30, night: Phai Database Studio 1.0.0 - a dark theme, colours, Help > About; open windows take Options at once

The owner asked for colours and a dark theme, version 1.0.0, and a Help menu with an About like
PhaiDesk's. Open Query windows should take new settings at once, not when they are next opened.

**Dark theme** (theme-dark.css beside theme.css): Phai's dark sheet with the program's red lifted
for a dark grey; the pane strips, paging buttons, tree and grids follow. Environment > General >
Color theme: Use the Windows setting (AppsUseLightTheme), Light, Dark. The choice holds for every
window, including one opened later, because Phai Studio gained `theme::set_program` (c3db6cd). A
form's own sheet and the debug-build theme watcher no longer replace it.

**Colours** (Fonts and Colors > Display items): Keyword, Type, String, Number, Comment (the SQL
boxes, `--code-*`) and Accent (the program's red; its hover and pressed shades follow). Choose...
opens Windows' colour box; Default returns to the theme's own colour. The swatch shows the colour
the chosen theme would use. Colours are kept as `option.color.<name>`. The program's sheet is
light or dark, plus `:root { ... }` with the chosen colours.

**Colours in the forms follow the theme**: the forms' fixed colours are now theme variables
(`var(--grid-header, #fbeeee)`, `--grid-alt`, `--pane-back`, `--pane-line`, `--diagram-back`).
Phai Studio gained `var(--name)` for form colours, read again when the theme changes. The database
diagram takes its colours from `--diagram-*` too, in both themes.

**Open windows take Options at once**: `options::on_change` holds a callback for each open Query,
Edit Rows and Diagram window. It sends each one its own work (begin_invoke): words in the new
language (relabel), the theme, the results' fonts, its title. A callback is dropped once its
window is gone. The main window relabels when the language, theme or colours change.

**Version 1.0.0** (Cargo.toml). **Help > About Phai Database Studio**: a Windows message box, as
PhaiDesk's. It gives the name and version (from CARGO_PKG_VERSION), what the program is, its files
(SQLite 3, SQLCipher 4 when encrypted), Monrak Net, https://phai-sql.monrak.net, © 2026 Monrak Net,
and "Made with Phai Studio.". Everything is in Thai too.

**Also**: the As text boxes are wider (the Thai words were cut off). The scenarios' pictures now use
PHAI_SELFTEST_SHOT: PHAI_SHOT is phai-ui's own variable, which photographs the first window after
800 ms and ends the program. That was the "shot::save ends the program" I wrongly reported before.

**Not done**: in the dark theme the grids' lines stay light, because Windows draws a ListView's
grid lines in a colour that can't be changed. Two kinds of words don't change language until they
are next written, both made when the window was: a grid's column headings set from the form, and
the paging bar's "Rows per page".

**Tests**: options::tests::the_theme_with_the_colours_chosen. Window test
the_dark_theme_and_a_colour_are_taken_by_every_window covers:
- Help > About shows "Phai Database Studio 1.0.0".
- With a Query window open, Options sets Dark, the keyword colour #ff8800 (from the colour box,
  PHAI_COLOR_ANSWERS) and Thai.
- The program's theme is then dark with that colour, and the open Query window's menu is in Thai
  ("รัน").
- A second Query window opened afterwards keeps the dark theme.
- settings.txt keeps all of it.

Pictures of the dark main window and Query window were checked. dbstudio: 37 unit and 25 window
tests pass, and clippy is clean. Phai Studio's library tests pass.

## 2026-11-30, late night: Phai Database Studio - SQL Lessons, in Thai and English (Help > SQL Lessons, F1)

The owner asked for SQL lessons in Thai and English, as a gift to whoever wants to learn: clear
examples to follow on the practice data, the story told first (what SQL is, where to start), as
Phai Studio's own guide does, with pictures of the program and a way to try SQL from the guide.

**The practice data** (lessons.rs `PRACTICE_SQL`) is a small shop: category (4), product (12),
customer (10, two with no phone, two who never ordered), orders (15: paid, shipped and cancelled)
and order_item (28). It is a phai-sql file of its own, `lessons\practice.phdb` beside the
settings. Reset Practice Data makes it again.

**18 lessons**, each with a title, explanation, example, exercise and answer in both languages:
1. SELECT
2. WHERE
3. AND / OR / IN / BETWEEN
4. LIKE and NULL
5. ORDER BY / LIMIT
6. Calculations and AS
7. Aggregates
8. GROUP BY / HAVING
9. JOIN
10. LEFT JOIN
11. Subqueries
12. CASE
13. INSERT
14. UPDATE / DELETE
15. CREATE TABLE and its rules
16. Indexes and the plan (SCAN, then SEARCH ... USING INDEX)
17. Transactions
18. Views and WITH

**Check My Answer** runs the learner's SQL and the lesson's answer, each on a fresh copy of the
practice data, then compares them:
- the rows (order-free, or in order where the lesson asks for it);
- or, for a change, a query run afterwards (Check::After).

When they differ it says why: a different column count, a different row count, the first row that
differs, rows right but in the wrong order, or the error. Another way to the same rows passes.

**The guide** (guide.rs): web pages made each time the window opens, in the language the program
shows, into `lessons\guide\`. The story comes first:
- What SQL is: database, table, row, column, primary key; what SQL does, by lesson.
- Where to start: the Lessons window with its picture, step by step, the buttons, how to learn.
- The practice shop: its diagram, drawn by Database Diagram's own code; every table with its rows;
  the CREATE statements.

Then each lesson: its explanation, its example with a **Try it** button, and the rows that example
really gives, run on the practice data by phai-sql as the page is made. Lesson 15's example says
how it stops (UNIQUE). Then the exercise. The look follows Phai Studio's guide (a sidebar, light
and dark), in the program's red. In an ordinary browser, Try it copies the SQL.

**The window** (lessons_window.phf, designed in Phai Studio):
- The pages on the left, the page itself in WebView2 on the right, and under it the SQL box, Run,
  Plan, Example, Check My Answer, Show Answer and Open in a Query.
- What came out shows in a grid with a line of words: green when right, red when not yet.
- A page's Try it button sends its SQL to the window (WebView2 postMessage); it goes into the box
  and runs.
- The page reached is remembered. Language and theme changes are taken at once (the pages are made
  again).

Phai Studio gained the page-to-program messages (0e3ba0a). dbstudio turns on phai-ui's `browser`
feature: webview2-com was already on this computer, nothing was downloaded. Its build.rs copies
WebView2Loader.dll, Microsoft's redistributable that webview2-com-sys brings, beside the program.
On a first clean build the DLL may not be built yet when build.rs runs; a warning says so, and the
next build copies it.

The pictures of the Lessons window in the guide (guide/lessons-window-en.png and -th.png) were
taken by the `lessons_picture` scenario (`--thai` for the Thai one, PHAI_SELFTEST_SHOT) and
shrunk to 1100 pixels wide.

**Not done**: the lessons teach the SQL that SQLite and phai-sql share. MySQL's and PostgreSQL's
differences (AUTO_INCREMENT, SERIAL, LIMIT and OFFSET forms) are mentioned only as "the details
differ". There are no pictures of the other windows in the guide yet.

**Tests**:
- lessons::tests: every example runs on phai-sql and gives rows (lesson 15's stops at UNIQUE, on
  purpose), and every answer passes its own check. Wrong answers are told why, other right ones
  pass, and the order is named when it is the fault.
- guide::tests::the_guide_is_made_in_both_languages.
- lessons_window::tests::a_file_as_an_address.
- Window test the_sql_lessons_are_run_checked_and_reset, which goes through:
  1. the guide opens on "What SQL is", then lesson 1's page;
  2. the page's Try it runs the example;
  3. a wrong answer gets "Your rows have 1 column(s); the answer has 2", then Show Answer passes;
  4. Next;
  5. lesson 16's plan is a SCAN, then a SEARCH after Run makes the index;
  6. after Reset, a SCAN again.
  It also checks that the practice file passes SQLite's integrity_check and has its 28 items, the
  page reached is remembered, and the guide's pages are there.

dbstudio: 42 unit and 26 window tests pass, and clippy is clean. Phai Studio's libraries pass.

## 2026-11-30, late night: the SQL guide shows the program's other windows

The owner asked for pictures of the other windows in the guide.

**What was done**: seven windows, each photographed on the practice data in English and in Thai
(guide/*-en.png, *-th.png, shrunk to 1100 pixels wide, about 1.6 MB in all):
- the main window (Explorer and Browse)
- the Structure tab
- the SQL tab with a JOIN run
- a plan (SCAN order_item)
- the Database Diagram
- Edit Rows
- a Query window with lesson 10's LEFT JOIN

"Where to start" gained a section on opening the practice data in the main window (File > Add
Connection, `%APPDATA%\Phai Database Studio\lessons\practice.phdb`), with the main window, the
SQL tab and the Query window shown. Each lesson where a window does the same thing shows it under
the example, as "In Phai Database Studio":

| Lesson | Picture |
|---|---|
| 1 | Browse |
| 9 | the SQL tab's JOIN, and the diagram |
| 10 | the Query window |
| 13, 14 | Edit Rows |
| 15 | Structure |
| 16 | the plan |

**How they are made again**: guide/take_pictures.py (Pillow). It makes the practice file with
sqlite3 from lessons.rs's PRACTICE_SQL. It starts the built program on it twice: as it is, then
with `--thai`. Each run uses selftest `guide_pictures`, which finds every menu item and window
title by the program's own words in that language (t()). Then it shrinks the pictures into guide/.

The Lessons window's own pictures (lessons-window-en/th.png) come from selftest `lessons_picture`:

```
PHAI_SELFTEST_SHOT=<png> phai-dbstudio.exe <a .phdb> [--thai] --selftest lessons_picture
```

`PHAI_SELFTEST_PAGE=2` photographs the practice-data page instead.

**Tests**: guide::tests checks the pictures are written and placed (Where to start, lessons 15 and
16). dbstudio: 42 unit and 26 window tests pass, and clippy is clean.

**Seen, not changed**: the Query window's menu "Query" has no Thai.

## 2026-11-30, afternoon: speed after review step 1 (3da6f2c, merged in 0a5514a)

Written late (the work was merged without its section). Four items, each measured before it was
changed; examples/bench_lookup.rs measures the first two.

### Point lookups in WAL mode (were 2.9x SQLite's time)

Timers put in for the measurement (taken out again) showed the lookup itself at 2.2 us against
SQLite's 3.1; all of the gap was starting a read for each statement, 44 us against SQLite's ~9:
`shm_head` 8.5 us (it asked the -shm for its length, metadata() on Windows, before reading it),
the read lock 1.8, the second read of the header to check it 2.4, the unlock 1.5.
- `shm_head` / `read_shm_data` (src/file/wal.rs): the -shm's header and read marks are read from a
  read-only memory view on Windows (src/storage.rs `MappedHead`: CreateFileMappingW /
  MapViewOfFile, made the first time the file holds its header, dropped before the DMS lock), as
  SQLite's os_win.c maps its wal-index; elsewhere one read of the whole header, a short file failing
  the read instead of its length being asked. Coherent with the WriteFile calls that change it, as
  SQLite's own mixing relies on; the -shm is never cut while a connection with a view holds DMS.
- `FileStorage::len` seeks to the end instead of metadata() (one light call; nothing here relies
  on the file position: every read and write gives its offset).
- Result (a busy machine, compare within a run): 4.2 us a lookup against SQLite's 4.4-7.7.
  Starting a read costs ~2.3 us now. Linux still reads the header with a call (group A item 4).

### INSERTs of written-out values (were 4.2x SQLite's time)

PHP without prepare and dump imports send each row as its own SQL text. Measured: parsing alone was
11.7 us a statement (tokenize 4, parse 7.7), keeping it in the parse cache 1.8, plan and run 6.4.
- `literal_insert` (src/sql/dml.rs): a one-row INSERT of values and no parameters gets the kept plan
  of its shape (table, columns, OR mode, number of values), the values passed as its parameters.
- `mask_values` + `Database::literal_shapes`: the text with each value masked (`?`) maps to that
  shape once learned, so the next statement of the same shape takes its values from the text with
  no parsing. It is learned from the parser the first time only when the values taken from the text
  are exactly the statement's (`same_values`: same types too); anything unusual (comments,
  parameters, hex numbers, a `;` before the end, `+5`, an expression) goes the usual way. The
  scanner follows the lexer and parser exactly: quotes and doubled quotes, x'..' blobs, numbers by
  `parser::number`, NULL, a minus after `(` or `,` folded as the kept plan folds it, and
  -9223372036854775808 an integer as `parser::unary` makes it (found by the random test).
- Result: 100,000 such INSERTs in one transaction 0.32-0.38 s against SQLite's 0.58-0.67 (were
  4.2x slower).

### Smaller ones

- Hash GROUP BY of plain columns: the key hashed and compared where it is in the row, copied only
  for a new group (no slots, no flat program per row).
- LIKE '%x%': `func::contains_ci` looks for the needle's first byte (either case) and compares only
  there, in func::like and the raw LIKE.

### Tests

tests/literal_inserts.rs (every kind of value, one shape with other types and constraint errors,
texts that must go the usual way, shapes across ALTER/DROP/CREATE TRIGGER, 3,000 random values of
every form in one shape); the whole suite (42 test binaries), sqllogictest 622/622, the 10-minute
soak (wal.rs changed): ok.

## 2026-11-30, night: group A - folder sync on Unix, review step 3 (the server) fixed

The owner's list of what touches nothing of Phai Database Studio; done on claude/group-a.

### Folder sync after a journal or WAL is made (3a6214a)

SQLite flushes the folder of a journal, super-journal or WAL it opens to create, once, with the
file's first flush (os_unix.c unixOpen's isNewJrnl -> UNIXFILE_DIRSYNC, unixSync); else a power
cut can lose the file's name though its bytes were flushed. `FileStorage::sync_dir_later` (set by
create_truncated, the journals, and by the WAL's writer) and `sync`: Unix only, errors ignored as
SQLite ignores them. Windows' NTFS needs nothing.

### Review step 3: Fable 5.2 on src/server (148k tokens), every finding fixed (5c91d55, 64ebe25)

- **A deep statement aborted the whole server** (any role, a guest too): the parser recurses per
  level of parentheses (more than 5 KB of stack each: 200 levels overflowed a 1 MB stack) and a
  Rust stack overflow kills the process. SQLite 3.54.1's parser has a stack of 2500 entries
  (SQLITE_MAX_PARSER_DEPTH: "Recursion limit"; a parenthesis costs 1 entry, measured 2493 levels;
  a function argument about 3, 830 levels; a CASE about 5, 498) and its expression trees stop at
  1000 (SQLITE_MAX_EXPR_DEPTH: "Expression tree is too large (maximum depth 1000)").
  - src/stack.rs: how much of the thread's stack is left (GetCurrentThreadStackLimits /
    pthread_getattr_np); `check` in the parser (expr, unary, primary), the expression compiler
    and `eval` refuses (Unsupported) when under 64 KB remain.
  - Parser: each nested expression counts 5 (the dearest construct), refused from 480 levels: a
    statement SQLite refuses is never answered here. The tree's height measured at the
    outermost expression (`height`, as sqlite3ExprCheckHeight counts it, parentheses no node):
    over 1000 is SQLite's own error; over what this thread's stack carries through every walk
    (`stack::expr_depth_limit`, ~300 on a 1 MB stack) is refused clearly.
  - The server's sessions get a 64 MB stack (`server::SESSION_STACK`, reserved, not used): there
    the answers are SQLite's up to its limits (tests/deep_sql.rs).
- SHOW ... LIKE matched by recursion per character with exponential backtracking: now a loop with
  one place to come back to.
- The login timeout was per read (a byte every 9 s held a slot for days): a watchdog closes the
  socket when the whole login passes login_timeout. A session that panicked kept its slot for
  ever: a guard gives it back.
- Memory: long data capped at max_allowed_packet (error 1153, the connection kept), prepared
  statements at 16382 a connection (error 1461, MySQL's max_prepared_stmt_count).
- Found while testing: long data was read after the NULL bit, so PHP's bind_param('b', $null) +
  send_long_data gave NULL; MySQL takes the long data first. Fixed.
- An AI or a guest ran table-free statements (no USE, or information_schema) on a database without
  its limits, and the time limit was only checked as pages were read: `limit_role` everywhere,
  `Pager::tick` in recursive CTEs (an endless one stops at 5 s).
- An AI or a guest saw every database's schema: information_schema, SHOW DATABASES / TABLES /
  COLUMNS / INDEX / TABLE STATUS / TRIGGERS / CREATE TABLE / CREATE TRIGGER and COM_FIELD_LIST
  now show only the tables granted to it (error 1142 for another), as MySQL shows a user only
  what it holds a privilege on.
- VACUUM INTO through the server wrote a file anywhere (a share too): refused (1227, MySQL's FILE
  privilege).
- A wrong login answer failed at once for a known user but asked for full authentication for an
  unknown one (user enumeration): a wrong answer always goes on to the full authentication.
- CREATE USER wrote the row (default role owner) then the role: one statement now.

Speed: the stack check in `eval` costs nothing measurable (bench_db 10M, main and the branch
alternated twice: within the machine's swing, the same ratios against SQLite, 0.3-0.6x).

Tests: tests/deep_sql.rs (large stack: SQLite's answers up to its limits; 1 MB stack: refused,
never an overflow), tests/server_security.rs (PHP: deep statements and patterns, the caps, a
guest's limits and view, VACUUM INTO; a raw slow login cut off); the whole suite, sqllogictest
622/622, the 10-minute soak ok.

### Not done (and why)

- The WAL-index header read from a memory view on Linux too: held back. On Unix a second
  connection in one process can take the -shm's DMS lock exclusively (fcntl locks are a
  process's) and clear a live -shm (review step 2); with a view that becomes SIGBUS. That bug
  first (SQLite shares one shm node per file in a process).
- Group A's remaining items: the server's per-statement cost on Linux (prepared insert 120 against
  MariaDB's 89 us; read every row), MySQL functions clients send (REPEAT...), other clients
  (HeidiSQL, DBeaver: installing), TLS on Linux (a crate: a download), best-of-three numbers for
  facts.md.
- From the review: a read-only connection can hold a read transaction (BEGIN) for the idle timeout
  (8 hours), pinning the WAL; tls.rs, alter.rs, showcreate.rs not reviewed in depth.

## 2026-11-30, night: group A item 3 - the server's prepared INSERT (foreign keys on)

Through phai-sql-server a prepared INSERT cost about twice an embedded one. Measured on Windows
(PHP mysqli, 20,000 prepared INSERTs in a transaction, the same server): 152-182 us an execute
with foreign_key_checks = 1, 74-86 us with 0. The server turns foreign keys on for every database
(MySQL's default), and dml::execute switched every fast plan off while they were on, even for a
table no key touches.

- `KeptDml` (src/sql/dml.rs): a kept plan and whether its table is free of keys (none of its own,
  none pointing at it: `fk_free`), worked out when the plan is made (the plan is tied to its
  schema's cookie). With keys on, a key-free table's plan runs; a keyed table's never does, though
  it was kept while keys were off (it falls back to the usual path, which checks the keys). The
  compile path refuses a keyed table while keys are on the same way.
- Result: 90-94 us an execute with keys on (were 152-182); 68-70 with them off.
- dml.rs held raw NUL bytes (the shape keys' separators, written by an earlier edit as the
  character, not the escape): now ` ` escapes, same strings.

Tests: tests/fk_fast_plans.rs (plans kept with keys off, then keys on: the child's key fails as in
SQLite, the key-free table goes on, UPDATE and DELETE alike); the whole suite (48 test binaries);
sqllogictest 622/622 (run before the owner's new rule; from now on only when the owner asks).

Not done: the ~20 us left between keys on and off (not found); read every row behind MariaDB on
Linux; the VM numbers not measured again with this.

## 2026-12-01, night: review step 4 (Fable 5.2 on the SQL layer) and its fixes

The owner's plan B for the night: Fable 5.2 reviews the SQL layer in four parts, read-only, each
difference confirmed against SQLite 3.54.1 with the `ask` example; then fixes, a test that failed
first for each, the suite. Branch claude/review-4, eight commits (22d0b0f .. 9d7b5df), merged
into main locally, not pushed. sqllogictest NOT run (the owner's rule), though the parser, exec,
dml, func, convert and schema all changed: run it when the owner says.

Fable's findings: 4a values/functions about 20 (plus the date functions), 4b parser/schema about
40, 4c query engine 15 groups, 4d data changes 15 groups plus three leaks in the AI masking guard.
One finding was wrong (4a: unicode(x'80') is 128 in SQLite, Fable said otherwise); every other one
reproduced.

### Fixed, as SQLite does it

- **4a** (22d0b0f, cf63312): unary + drops affinity; `x IS [NOT] TRUE/FALSE`; sum/total/avg with
  infinities (an overflowed correction left out, NaN is NULL); min() keeps the last of equals;
  char(), unhex(), quote() of a real (%!0.15g), abs(-0.0), round() never -0.0, unicode() of a blob,
  zeroblob() past 1e9; iif() with 2+ arguments; aggregates' argument counts in SQLite's words;
  digit separators (1_000); CAST AS NUMERIC by sqlite3RealSameAsInt; -0x8000000000000000 too big.
  datetime.rs is now a line-by-line port of date.c (state carried between modifiers, auto,
  floor/ceiling, end of ..., +HH:MM, +YYYY-MM-DD, subsec, 24:00, %G %g %V, no trimming, the century
  term before year 0); strftime() with no arguments is NULL.
- **4b** (7a782e6, b5c4e8c): table-level UNIQUE/PRIMARY KEY keep COLLATE and DESC, autoindexes made
  and numbered as sqlite3CreateIndex does (the old numbering put wrong index names into WITHOUT
  ROWID files); a recursive CTE with an aggregate (it ran for ever, 6.4 GB) or two references
  refused; a CTE that reads itself is recursive without RECURSIVE; CREATE TABLE read by parse.y's
  grammar and checked as build.c (new src/sql/tablecheck.rs: duplicate columns, two keys,
  AUTOINCREMENT, WITHOUT ROWID without a key, STRICT types, collations, DEFAULT/CHECK/generated
  rules, key columns, FK counts, TEMP in main), CREATE INDEX/VIEW/TRIGGER checks; RENAME COLUMN
  changes only the renamed table's column in views; a "name" naming no column is a string;
  abs() OVER/FILTER, two-column sub-selects, duplicate WITH names, NATURAL JOIN ... ON, x.t.c,
  INDEXED BY unknown, a view's column count refused; sqlite_schema text without main., DROP COLUMN
  as dropColumnFunc cuts; PRAGMA user_version/application_id/foreign_keys/page_size/table_info
  types/collation names; DROP/ALTER messages.
- **4c** (f6b3419, 0dc57a3): RIGHT/FULL JOIN with a WITHOUT ROWID right table (rows repeated);
  a RIGHT JOIN's unmatched pass checks every WHERE term; USING/NATURAL columns coalesced after
  RIGHT/FULL; row-value [NOT] IN (SELECT) with three-valued logic (CE::InRow); min/max aggregate,
  IN list, compound subquery, scalar subquery affinity/collation as SQLite; a compound compares by
  the first arm's collation that has one, equal rows as multiSelectByMerge keeps them; scalar
  min/max/nullif by collation; same-named subquery columns, forward CTE references, row values in
  BETWEEN/CASE; HAVING without aggregate, aggregate only in ORDER BY, nested window, VALUES ...
  LIMIT, "1st ORDER BY term" messages, LIMIT can't see outer columns. Windows: PARTITION/ORDER BY
  and min/max by collation (declared and explicit), RANGE frames with offsets as
  windowCodeRangeTest, frame offsets/ntile/lag/lead/nth_value arguments as SQLite takes them, a
  window name defined twice is the later.
- **4d** (164c4f4, 9d7b5df): the AI masking guard leaked: a view of `SELECT * FROM customers`
  (or a view over a view) came back unmasked, a result alias in WHERE/GROUP BY/HAVING was a
  guessing oracle, GROUP BY 1 grouped real values, `*` beside a view/CTE put masks on the wrong
  columns: all refused now (tests/review_4d_guard.rs). Constraint-level ON CONFLICT
  (Conflict::Default, OE_Default) kept and used; uniqueness checked in SQLite's index order;
  UPSERT clauses matched to targets as upsert.c; AUTOINCREMENT's sqlite_sequence only goes up;
  INTEGER PRIMARY KEY to NULL is datatype mismatch; STRICT key columns NOT NULL; RETURNING `*`
  only the table's columns, t.*/aggregates/windows refused, after the row is gone for DELETE,
  through INSTEAD OF triggers; UPDATE FROM takes the last match; a self-parent row's FK and its
  cascades; foreign_key_check with missing parents and WITHOUT ROWID children; DROP TABLE under a
  deferred key; the outer OR clause overrides trigger statements; RAISE takes an expression;
  UPDATE OF triggers by the SET's names; changes(), total_changes(), last_insert_rowid();
  integrity_check(nope).

### Not done (and why)

- Silent differences left (should become Unsupported or be fixed): UPDATE works out SET
  expressions during the WHERE scan, not after re-reading the row (shows only when an earlier
  row's trigger/cascade/REPLACE changes a column a later row's SET reads); changes() approximate
  under FAIL and inside trigger bodies; 'now' read per call, not once per statement; equal-value
  pick in a compound when SQLite reads through an index (plan-dependent); a CHECK with several
  errors reports the first (SQLite the last); local time from the Windows API, not localtime_s.
- Refused with Unsupported: an aggregate of only outer columns inside a subquery (needs the outer
  query compiled as an aggregate); `main.t` when a WITH also names t (Source::Table has no schema);
  UPDATE/DELETE with an alias or INDEXED BY; RETURNING naming an UPDATE ... FROM table; a new rowid
  past the largest without AUTOINCREMENT (SQLite picks at random); char() of a surrogate.
- Not done: timediff(); JSON subtypes through json_extract and pass-through functions, JSON5/blob
  input, path edge cases; aggregate ORDER BY (a syntax error); collations in max()/nullif() of
  JSON; invalid UTF-8 text; keywords usable as names (parse.y's fallback list); compound ORDER BY by
  a later arm's name; ADD COLUMN NOT NULL / CURRENT_TIMESTAMP on an empty table; whole-database
  foreign_key_check order (SQLite's hash order); the ORDER BY sorter's run files are plain for an
  encrypted database (noted before).
- 0dc57a3 may not build alone (it holds an exec.rs hunk whose Database fields come in 9d7b5df);
  HEAD builds.

Tests: tests/review_4a.rs, review_4a_datetime.rs (about 6,000 date queries compared), review_4b.rs,
review_4c.rs, review_4c_window.rs (192 RANGE frame queries), review_4d.rs, review_4d_fk.rs,
review_4d_guard.rs, all Pair against SQLite with integrity checks; the whole suite on HEAD.

## 2026-12-01, afternoon: benchmarks on equal terms, and where the write memory went

The owner asked for every database measured on the same terms, then why phai-sql takes three
times SQLite's memory when writing.

### Equal terms (5632068, logs in docs/bench-logs/2026-12-01/)

- SQLite's page cache set to phai-sql's 8,000 KiB in bench_db and bench_write (its default is
  2,000 KiB; the earlier "0.6x on the index range" was the cache, not the code: equal, it is 1.0x).
- docs/bench-mysql/run.sh: MySQL gets a fresh data folder every run (it reused one before), no
  binary log, and its buffer pool from MYSQL_POOL (8M as ours, or 128M, its default).
- The Linux VM: vm_bench_eq.sh runs a MariaDB instance of its own (`--no-defaults`, a fresh data
  folder each round), the VM's own MariaDB untouched.
- InnoDB at an 8 MB pool falls apart (MariaDB: DELETE half 140 s against 0.8 s at 128 MB), so
  facts.md gives both and says to quote the 128 MB column. Against MariaDB at 128 MB PhaiSQL Server
  loses the insert in one transaction (1.55x slower) and reading every row (1.7x); against MySQL 8.0
  it ties reading every row. facts.md has every number with its spread.

### Where the memory went (36b91b5, then this change)

bench_write got `--temp-mb` and a counting global allocator (the Rust heap's peak per phase).
At 1, 3 and 10 million rows alike: insert 16.3 MB of heap (the cache's 8 MB and the dirty pages'
8 MB, kept apart; SQLite counts dirty pages inside its cache), UPDATE / DELETE 38 MB. temp_memory
was not it (8 MB or 64 MB: the same peak and time; the leaf-by-leaf UPDATE / DELETE batches its
index changes in 1.5 MB instead). The fixed ~22 MB came from each spill and commit:
`spill_to_file` read every original page into a Vec (up to 8 MB), `journal::write_part` then
copied them all into one buffer (another 8 MB) before writing, and the run buffer (up to 4 MB).

### The change

- journal.rs: `write`, `Writer::create`, `Writer::append` take the page numbers and a closure
  (`Original`) that reads a page's original straight into the journal's buffer; `write_part`
  writes the buffer every 256 KB (CHUNK) and reuses it. The order is SQLite's as before: the
  records with the header's magic and count still zero, flushed, then the header, flushed; a part
  torn anywhere is not played back. The bytes on disk are the same.
- pager.rs: `original` / `original_page` replaced by `original_page_into` (and `original_into`
  with the reuse-the-cache decision made before the spill borrows its state); spill_to_file and
  the commit in database.rs pass the page list and the closure.

Measured (bench_write --only ours, the old and the new build alternating; logs
write-journal-fix.txt, write-journal-fix-3m.txt): heap during UPDATE / DELETE 38.1 -> 24.9 MB,
process peak 51-54 -> 36-40 MB at 10M rows and 48-49 -> 34-35 MB at 3M. Speed the same within
the machine's swing (3M rows, 5 pairs: UPDATE best 3.61 -> 3.52 s, median 4.10 -> 4.11 s;
DELETE best 1.78 -> 1.74 s, median 2.01 -> 1.94 s).

### Not done yet

- The cache and the dirty pages kept apart (16 MB where SQLite holds 8): counting dirty pages
  inside the cache changes how often a spill comes, so it needs its own speed measurements.
- The run buffer of the spill and the commit (4 MB) could be smaller; not measured.
- The process holds 12-16 MB more than the heap (the program and what Windows' allocator keeps).
- sqllogictest not run (the change is below the SQL layer; the owner says when).

Tests: the journal / spill / crash / WAL / savepoint test files, then the whole suite (all pass);
the 10-minute soak (SOAK OK: rollback 29,375 and WAL 8,446 phai-sql commits beside SQLite's
writer, integrity_check ok on both).

## 2026-12-01, evening: dirty pages counted inside the cache

The owner said to go on with the next memory point: phai-sql kept its page cache (8 MB) and the
write transaction's changed pages (up to 8 MB more) apart, where SQLite counts its dirty pages
inside the one cache_size.

### As SQLite does it

SQLite's pcache holds cache_size pages in all, clean and dirty. When it needs a page and every
page it could let go is dirty, it spills (pagerStress), one page at a time. phai-sql still spills
all its changed pages at once when there are more than the cache holds (the same moment as
before); what changed is that the clean pages make way for them.

### The change (pager.rs)

- `Cache::room(held)`: the clean pages the cache keeps while `held` changed pages are in memory,
  `capacity - held`, but never fewer than an eighth of the cache (and 32), so a read still has
  room until the spill. `insert` and `make_room` take that room; `clean_page` passes
  `room(dirty.len())`, and reads ahead at most half of it.
- `store_rc`: a page newly changed evicts clean pages (Clock) down to the room, their buffers
  recycled for the next change.
- After a spill or a commit the pages go into the cache with the whole capacity, as before.

Measured (bench_write --only ours, 9b863f1 and the new build alternating; logs
write-cache-fix*.txt): heap during insert 16.3 -> 13.2 MB, during UPDATE / DELETE 24.9 / 23.6 ->
18.1 / 16.8 MB; process peak at 10M rows 37 -> 26 MB, at 3M 34-38 -> 24-29 MB, WAL 3M 51-53 ->
43-44 MB, WAL 1M 40-41 -> 32 MB. Speed the same in rollback mode (3M, 5 pairs; 10M, 2 pairs). WAL
at 3M swings 2-3x within a set (8 pairs: the new build's median 13-18% slower, its best faster),
so it was measured again at 1M, 10 pairs with the order alternating: UPDATE best / median 0.668 /
0.715 -> 0.682 / 0.743 s, DELETE 0.407 / 0.459 -> 0.369 / 0.446 s. SQLite in the same round: 16 MB
at 3M and 10M; phai-sql now takes 1.6x its memory at 10M rows (it was 3.2x this morning).

### Not done yet

- The spill's run buffer (up to 4 MB) is what the insert's heap still holds above 8 + 1 MB.
- WAL mode takes more than rollback mode (3M rows: 43 MB against 25; heap during the insert
  41.7 MB). Not looked into yet: write_frames builds every frame of a spill in one buffer (up to
  ~8 MB, kept between calls), and the transaction's frame list and map grow with its frames.
  SQLite in WAL mode not measured alongside.
- sqllogictest not run (the change is below the SQL layer; the owner says when).

Tests: spill, journal_modes, journal_sqlite, savepoint, wal, crash_encrypted, then the whole suite
(all pass); the 10-minute soak (rollback 29,201 and WAL 8,169 phai-sql commits beside SQLite;
integrity_check ok in both).

## 2026-12-01: Phai Database Studio moved to its own repository

The owner asked for Phai Database Studio to be a project of its own. It is now
`D:\Project.Rust\phai-database-studio` (github.com/kirati-ai/phai-database-studio, pushed at the
owner's word), with its 33 commits from here kept: each phai-sql commit that changed
`phai-dbstudio/`, as a commit of that folder alone, same author, dates and message. Its last tree is
the folder's tree here, byte for byte.

**Here**: `phai-dbstudio/` taken out. CLAUDE.md points to the new repository. docs/brand/make_logos.py
writes the program's icon into `../phai-database-studio`. AGENTS.md's garden has its row (as in
Phai Studio's and Phai OS's). The sections above about the program stay as they were written; the
new repository's HANDOFF.md starts with copies of them.

**What ties them**: the program builds on this folder by path (`phai-sql = { path =
"D:/Project.Rust/phai-sql" }`), so a change to the engine's public API is felt there; its
ENGINE-NEEDS.md lists what it wants from the engine.

**Tests**: there, 42 unit and 26 window tests pass against this folder as it is now, and clippy is
clean. Nothing in the engine changed here.

## 2026-12-01, night: WAL mode's memory

WAL mode took nearly twice rollback mode's memory (3M rows: 43 MB against 25; heap during the
insert 41.7 MB). bench_write got `PHAI_BIG_ALLOC_KB=N`: every allocation of N KB or more printed
with its backtrace (build with CARGO_PROFILE_RELEASE_DEBUG=1 for names), and each phase now also
prints the heap held after it. It showed three things.

### What was found and changed

- **wal.rs `write_frames` doubled its buffer.** It put every frame of a spill (about 2,000) into
  one buffer kept between calls and shrunk back to 8 MB; the next spill needed a little more, so
  the Vec doubled to 16 MB, with 24 MB held during the copy. Now the frames are put together and
  written WRITE_CHUNK (256 KB) at a time from one buffer of that size. The bytes and the order of
  the frames are the same; under the crash test each frame is still its own write.
- **The transaction's frame list.** `Pending.frames` held the page of every frame the
  transaction wrote, to index them at the commit; a big transaction rewrites its index pages
  spill after spill, so at 3M rows that list ran into millions and doubled like the buffer. Now
  each write_frames puts its frames into the wal-index as soon as they are written, as SQLite's
  walFrames does (readers look at no entry past the last commit's mxFrame); `Pending` keeps a
  count and the page-to-newest-frame map. `index_frame`'s `committed` is now the last frame that
  stays (the last commit and the frames this transaction already wrote), so entries left by a
  writer that never committed are cleared as before, never this transaction's own. A rollback
  leaves its entries past mxFrame in the -shm, as SQLite's do; the next writer, phai-sql or
  SQLite, clears them on its way.
- **The rollback mode's run buffer.** The spill and the commit each built runs of pages side by
  side up to 4 MB; one function, `pager::write_runs`, does it for both now, 256 KB at a time
  (RUN_CHUNK).

Heap (the allocator counter, which the machine's other work doesn't change): WAL 3M rows, insert
41.7 -> 10.3 MB, UPDATE 25.7 -> 16.8 MB; WAL 1M, insert 31.7 -> 9.6 MB; rollback 3M, insert
13.2 -> 9.4 MB. The owner was using the machine for other work during the timing runs and said not
to keep those numbers: speed and the process's peak after this change are not measured on a quiet
machine, and SQLite in WAL mode not measured alongside.

### Not done yet

- Timings after this change, on a quiet machine; SQLite in WAL mode beside it.
- The UPDATE / DELETE fast paths' batch of index changes grows by doubling (1.2 -> 2.5 MB,
  1.5 -> 3 MB in the trace); it could be made its full size at once.
- sqllogictest not run (the change is below the SQL layer; the owner says when).

Tests: spill.rs `a_rolled_back_wal_spill_with_sqlite_alongside` (new: phai-sql spills in WAL
mode and rolls back with SQLite holding the file open; SQLite writes over the frames, small and
then big enough to spill, and rolls back a spill of its own; each side reads the other's commits;
integrity_check ok); the wal, spill, concurrency, crash_encrypted, journal and savepoint files,
then the whole suite (all pass); the 10-minute soak, which passed on the third run (rollback 26,436
and WAL 8,905 phai-sql commits beside SQLite; integrity_check ok in both). The first two runs
stopped at 3.8 and 1.2 minutes on the same thing: the phai-sql reader of the rollback-mode file
waited out its 10-second busy timeout ("database is locked"); no wrong read, no bad file. The
machine was busy with the owner's other work then (the rollback writer made 745 commits in the
second run's first minute, against about 2,900 a minute on a quiet machine), and the build before
this change (c527a21) passed its own soak between them. This change touches rollback mode only
in the size of a write (256 KB runs instead of 4 MB, and the soak's transactions are a few pages):
taken as the machine, not the code, but a reader starved for 10 s by two busy writers is worth
watching if it comes back.

## 2026-12-02: WITH before INSERT, UPDATE and DELETE; a view no longer sees the WITH around it

The owner said "ทำต่อ". The next item of the 2026-11-29 end-of-day list that needs no idle
machine was its "small gaps": `WITH ... INSERT` (the column after a table constraint was fixed in
6588b86). `WITH c AS (...) INSERT / REPLACE / UPDATE / DELETE` was a syntax error here; SQLite
takes all four (parse.y's `cmd ::= with insert / update / delete`).

### As SQLite does it

- The WITH's names are seen by the statement's own queries and expressions: an INSERT's SELECT or
  VALUES, UPDATE's SET, FROM and WHERE, DELETE's WHERE, an upsert's DO UPDATE, RETURNING.
- The table changed is always the schema's (`WITH t AS (...) INSERT INTO t SELECT * FROM t` puts
  the WITH's rows into the table t).
- A trigger's statements and a foreign key's actions never see it: they read the schema's tables.
- An INSERT's SELECT may have a WITH of its own: it is nearer (shadows the outer names), and the
  outer WITH's queries don't see its names.
- Inside a trigger's body a WITH may only be a SELECT's (`WITH ... INSERT` there is
  `near "INSERT": syntax error`, as SQLite says).

### The change

- ast.rs: `Stmt::Insert / Update / Delete` carry `with: Vec<Cte>`.
- parser.rs: `with_clause` (the WITH list, taken out of `select_body`), `select_tail`,
  `no_qualified_cte` (main.t where the WITH names t, refused as for a SELECT), `update` and
  `delete` as functions; `statement` reads a WITH, then the DML or the rest of the SELECT. The
  trigger body reads a WITH only as a SELECT.
- dml.rs: `W::with` holds the running statement's WITH; `change_here_inner` sets it for the
  statement and puts back what was there after (a trigger statement or an action runs with its
  own, empty). `pick_select`, `wr_pick`, RETURNING's SELECT and view_change's SELECT (trigger.rs)
  are made inside it; the INSERT's SELECT through `exec::select_rows_in` (a compiler whose
  outermost scope is the WITH, so the SELECT's own WITH is nested inside it). Such a statement
  takes no fast plan and no literal-insert shape.
- exec.rs: `Compiler::with_outer`, `select_rows_in`. **A view is compiled with no WITH in sight**:
  before, `WITH t AS (SELECT 42 AS a) SELECT * FROM v` (v over the table t) gave 42; SQLite reads
  the table (a silent difference, found while testing this, older than this change).

### Refused, not done

- A WITH name that is the name of the table an UPDATE or DELETE changes, or an INSERT with
  DO UPDATE changes: Unsupported. The queries made for the statement read that table by name
  inside the WITH, and the compiler can't tell the table from the WITH's name there (SQLite
  reads the table). Rare; it needs the target marked as never a CTE (Source::Table has no room).
- `WITH c AS (...) UPDATE main.c ...`: SQLite says "no such table: main.c", phai-sql
  "no such table: c" (only the message's prefix).

Tests: tests/with_dml.rs (8 tests, Pair against SQLite: INSERT / REPLACE / RECURSIVE / nested
WITH, UPDATE ... FROM, DELETE, RETURNING, upsert, WITHOUT ROWID, triggers and a cascade that
must read the tables, views, the refusals, the same statement again and with a parameter); the
whole suite (58 test runs, all pass; first written here as 59, a miscount). sqllogictest at the owner's word afterwards: 622 of 622 files clean, 0 statements and 0 queries
wrong (210,786 statements, 5,729,093 queries, 90.8 s).

## 2026-12-02: "เรียน SQL กับ Phai", an SQL guide in Thai and English; the README

The owner asked for SQL help in HTML, Thai and English, in detail, from the start to advanced
SQL, as a gift (วิทยาทาน), and a good-looking README on GitHub; then: readable and easy, not big
letters, the same look as Phai Studio's help.

### The guide (docs/learn)

- 36 chapters in 6 parts (toc.txt), Thai first, each with its English twin: getting started,
  summing up and combining, changing data, designing a database, advanced (WITH, recursive,
  windows, views, triggers, JSON, Thai text), in real work (speed, safety, a cheat sheet). Each
  chapter ends with exercises and a folded answer. The practice data is Phai Database Studio's
  SQL Lessons shop (docs/learn/src/practice.sql, a copy of its PRACTICE_SQL).
- **Every example runs as the pages are made** (examples/learn.rs): on phai-sql and on SQLite,
  each chapter from a fresh copy of the shop; the result shown is phai-sql's; the build fails
  when the two disagree (rows, column names, changes, error messages), when an `error` block's
  last statement doesn't fail, or another fails. `PHAI_LEARN_SHOW=1` prints each result as text
  for whoever writes; `learn <prefix>` checks chapters without writing.
- The look is Phai Studio's help (its help.css and help.js taken as they are: the sidebar's
  folding groups, search, put away and back; .lead, .note, .warn, .try, .cards, .pager), plus SQL
  colours, results joined under their example, folded answers, a copy button, and a link to
  the same page in the other language. Static files, no internet.
- docs/learn/src/WRITING.md says how to write a chapter (the Markdown, the flags, what phai-sql
  doesn't do). Chapters 01-02 were written here as the model; 03-36 by six helpers in parallel,
  each chapter's check passing; then the whole site built with no problem.
- Checked in the browser (desktop and phone width): a box's numbered list, the language link (in
  the menu, the head is Studio's), the copy button over code that scrolls.

### What writing it found in phai-sql (not fixed yet; the chapters say so or step around)

1. (Fixed the same day, see the next section.) **A recursive CTE without an end ignores the outer LIMIT and never returns**:
   `WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n) SELECT x FROM n LIMIT 5`
   (SQLite: 5 rows). Chapter 27 has a WARN box to take out when fixed.
2. (Fixed, see "the differences the guide found" below.) Through a view's INSTEAD OF trigger, `execute` returns 1 row changed; SQLite's changes() is 0.
3. (Fixed, see below.) ORDER BY inside an aggregate (`string_agg(name, ', ' ORDER BY price)`): a syntax error here
   (known since review 4); chapter 9 shows it as norun.
4. (Fixed, see below.) A compound's ORDER BY matches only the first SELECT's names (SQLite also takes the column
   and a later arm's alias) (known since review 4).
5. (Fixed, see below.) Messages: `WHERE price > avg(price)` in a non-aggregate query ("misuse of aggregate function
   avg()" in SQLite, "misuse of aggregate: avg()" here); ORDER BY before UNION ("ORDER BY clause
   should come after UNION not before" / a syntax error); a window's alias in WHERE ("misuse of
   aliased window function place" / "no such column: place").
6. `PRAGMA optimize`: Unsupported (SQLite takes it). Still so: it needs ANALYZE (see below).
7. (Fixed, see below.) Speed, not results: `LIKE 'abc%'` never uses an index (SQLite does with a NOCASE index); a
   composite primary key's index isn't used for `WHERE order_id = 9` (rows come in rowid order).

### The README

Thai first, then English: the mark, what phai-sql is, a table of what it has, how correct it
is (each point from docs/facts.md, with its limits), getting started (the example built and run:
it prints `[Text("กาแฟ"), Real(55.0)]`), the server, the guide, what isn't there, the folders.
No other product is compared.

Tests: `cargo test --release --example learn` (the statement splitter on Thai text, reals as
SQLite writes them); the guide's build is its own test of 36 chapters x 2 against SQLite. The
engine didn't change.

## 2026-12-02: a recursive CTE stops at the query's LIMIT

Found while writing the guide's chapter 27: `WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT
x + 1 FROM n) SELECT x FROM n LIMIT 5` never returned (SQLite: 5 rows). phai-sql made every row
of a recursive CTE before the query read the first (`core_subs`), so an endless CTE never ended.

### As SQLite does it

SQLite runs a CTE read by the query's outermost loop as a co-routine: each row taken off the
queue is handed to the query before the recursive part runs for it, and when the query has
enough (its LIMIT, or an EXISTS's first row, or a scalar subquery's LIMIT 1) the recursion
stops. Where the query must see every row first (ORDER BY, an aggregate) the CTE is made whole,
and an endless one runs on in SQLite too.

### The change (src/sql/exec.rs)

- `Runner::recursive_each`: the queue loop of `recursive`, each row handed to a callback that
  may say stop; `recursive` collects through it.
- `core_subs` leaves the outermost level unmade (None) when it is a recursive CTE and the core
  has no RIGHT JOIN pass; `join_at` streams it through `recursive_each`, filling the level's
  slots and going on to the next levels for each row. The query's LIMIT stops the emit, which
  stops the recursion. Any other level is made whole as before.
- The rows' order and the CTE's own LIMIT / OFFSET are unchanged.

Found while testing: `SELECT a FROM t WHERE EXISTS (SELECT 1 FROM n WHERE x = a + 5)` with an
endless n: phai-sql now answers; SQLite makes the CTE whole there and never ends (left out of the
test, nothing to compare with).

Tests: tests/recursive.rs `the_query_limit_ends_an_endless_cte` (Pair against SQLite, a 10 s time
limit so a hang fails: LIMIT, OFFSET, a join, LIMIT 0, a correlated scalar subquery, the CTE's own
LIMIT, UNION, dates; and the cases still made whole: aggregate, ORDER BY, the CTE on a LEFT
JOIN's inner side; WITH ... INSERT ... LIMIT 100); the whole suite (58 test runs, all pass).
sqllogictest (the owner's word, 2026-12-02): 622 of 622 files clean, 210,786 statements and
5,729,093 queries, 0 wrong, 57.7 s. The guide: chapter 27's
warning replaced by a runnable example of the outer LIMIT and a warning about ORDER BY and
aggregates; the builder rebuilt with the fixed engine; the site written again.

## 2026-12-02: the differences the guide found, fixed (five of six); FILTER as a real filter

The owner's word ("Fix them") on the list in "เรียน SQL กับ Phai" above. Each is compared with
SQLite in tests/guide_found.rs.

1. **changes() after an INSTEAD OF trigger is 0** (`trigger.rs` `view_change` returns 0): the
   rows of a view the triggers ran for aren't counted, as SQLite counts; what the triggers
   themselves change still goes into total_changes.
2. **Three error messages, as SQLite gives them.**
   - An aggregate written in WHERE: resolve.c refuses it in a query that is no aggregate
     ("misuse of aggregate function avg()"); in one that is (GROUP BY, or an aggregate among
     the results) it lets it through and the code generator finds it ("misuse of aggregate:
     avg()"). `exec.rs` picks the message by `is_agg`. The guide's chapter 9 caught the second
     form the first time round.
   - ORDER BY or LIMIT before UNION / UNION ALL / INTERSECT / EXCEPT: "ORDER BY clause should
     come after UNION not before" (parserDoubleLinkSelect: the one nearest the end named, ORDER
     BY before LIMIT). `parser.rs` `select_body` reads the clauses after each SELECT of a
     compound and reports when the whole SELECT is read; after VALUES they are still a syntax
     error.
   - A window function's alias in WHERE or GROUP BY: "misuse of aliased window function rn"
     (`window::is_window_alias`, the rewritten query's "no such column" turned into it).
3. **A compound's ORDER BY by a later SELECT's names** (resolveCompoundOrderBy): each term is
   tried on each SELECT from the first: a number; an AS name of that SELECT; or an expression
   equal to one of its results once both are resolved there (`Compiler::arm`, `canonical`:
   the expression with each column written as the place it resolves to, compared as text).
   `ORDER BY u.c`, `ORDER BY t.a`, `ORDER BY a + 1`, `ORDER BY count(*)` all as SQLite.
4. **An aggregate's own ORDER BY** (`string_agg(x, ',' ORDER BY y)`, SQLite 3.44+). `Expr::Func`
   has `order`; the aggregate's rows are kept per group as (keys, arguments) and given to it
   sorted when the group ends, ties in the order they came (SQLite's sequence number). min()
   and max() take no notice of it (NEEDCOLL). DISTINCT on one argument ordered by itself keeps
   one of equal keys, the last (bOBUnique); other DISTINCTs drop repeats before sorting. A
   number in it is a constant. Errors as SQLite: on a function that isn't an aggregate or with
   OVER ("ORDER BY may not be used with non-aggregate f()"), after `*` (a syntax error); on a
   call with no arguments it is ignored. Not done: the rows are held in memory (SQLite's
   ephemeral table can spill to disk).
5. **FILTER is a real filter now** (found while doing 4): it was rewritten as `CASE WHEN f THEN
   x END`, which json_group_array turned into `[null,3,null]` where SQLite gives `[3]`.
   `Expr::Func` has `filter`; a row the FILTER doesn't let through is not given to the
   aggregate at all. `count() FILTER (...)` is taken (it was refused), and `row_number()
   FILTER (...) OVER ()` refused as SQLite refuses it ("FILTER clause may only be used with
   aggregate window functions").
6. **Indexes a PRIMARY KEY or UNIQUE makes are used** (`access`: their columns from
   `Table::autoindex`). `WHERE order_id = 9` on `PRIMARY KEY(order_id, product_id)` used to
   read the whole table, the rows in rowid order; now a search, the rows in the key's order
   as SQLite gives them.
7. **`col LIKE 'abc%'` and `col GLOB 'abc*'` steer an index** (whereexpr.c's LIKE
   optimization): the range 'ABC' <= col < 'abd' on an index under NOCASE for LIKE ('abc' ..
   'abd' under BINARY for GLOB); the range is read again as BLOBs, which sort after all text and
   can match (SQLite's second pass); the LIKE is still checked on every row, so the result can't
   change. Only TEXT columns (no number missed), only UTF-8 files, the pattern a literal, the
   ESCAPE a literal of one character. The upper bound's last character is the next code point
   (a Rust string must be UTF-8; the range is still a superset). One run on a busy machine,
   not for docs/facts.md: 300,000 rows, `LIKE 'abc%'` 0.028 ms against 8.6 ms for `LIKE
   '%abc%'`; `WHERE o = 77` on a two-column key 0.011 ms against 26 ms for a full scan.

**Not done: `PRAGMA optimize`** stays refused (Unsupported). In SQLite 3.54.1 it runs ANALYZE
on the tables it picks (a table with an index that has no statistics and is not empty; with
0x10000 every table, by a size check), writing sqlite_stat1 and sqlite_stat4 into the file.
Taking it means ANALYZE first, exactly (stat1's numbers, stat4's 24 samples, analysis_limit),
then optimize's choice of tables. Its own item, for the owner to order.

Found while testing, not fixed (row order only; the rows are right):
- A window query with no ORDER BY of its own gives its rows in table order; SQLite gives them
  in the window's order (`SELECT a, sum(a) OVER (ORDER BY a) FROM t`).
- SQLite reads a covering index whole when it is narrower than the table (`SELECT y FROM t`
  with an index on y gives y's order); phai-sql reads the table. Matching it means SQLite's
  width estimates (estimateTableWidth / estimateIndexWidth).
- `WHERE order_id IN (9, 2)` on an index and a WITHOUT ROWID table's UNIQUE index for `sku >
  'b'`: SQLite reads the index, phai-sql the table.

The guide: chapter 9's `string_agg(name, ', ' ORDER BY price)` runs (it was `norun` with a
note); chapter 14's ORDER BY before UNION is an `error` block showing SQLite's message, and its
warning says phai-sql takes the later SELECT's names too; chapter 25 has a tip on `LIKE
'Chiang%'` and a NOCASE index (SQLite's plan checked: `SEARCH ... (city>? AND city<?)`). The
site written again; every chapter agrees with SQLite.

Tests: tests/guide_found.rs (six tests, Pair against SQLite with integrity checks); the whole
suite (59 test runs, all pass). sqllogictest (the owner's word): 622 of 622 files clean,
210,786 statements and 5,729,093 queries, 0 wrong, 84.5 s.

## 2026-12-02: the silent differences of review step 4, and what checking them found

The owner's word ("Start them, ทำให้ครบๆ เลย") on review step 4's list of differences that gave
no error. Each item was first reproduced against SQLite 3.54.1 with the `ask` example (which now
prints both engines' setup errors instead of stopping), then fixed; tests/quiet_differences.rs
compares them all with SQLite.

1. **UPDATE works each row's SET out when the row's turn comes** (update.c's second pass): the
   WHERE picks the rows first; then each row is read again and its SET worked out from it, so a
   trigger, a foreign key action, an OR REPLACE or a correlated subquery of this UPDATE sees
   what was changed before (`3 | 1031`, not `3 | 31`; `sum(x.v) ... WHERE x.id <= t.id` gives
   1, 3, 7). A subquery that reads no column of the row is worked out once per statement, at its
   first use (OP_Once): the per-row plan runs with one `Runner` (`exec::run_plan_in`), whose run
   number keeps that result. The per-row plan is `SELECT <SET> FROM t WHERE rowid = ?` (by the
   key for WITHOUT ROWID), compiled once. Used when the update isn't one pass: triggers,
   actions, REPLACE, constraint clauses, generated columns, or a SET with a subquery
   (`reads_subquery`, which also keeps such an UPDATE off the fast and compiled paths). UPDATE
   ... FROM is as before: SQLite works its SET out with the join too.
2. **changes() after OR FAIL / OR ROLLBACK, and inside trigger bodies.** `W::progress` counts
   the statement's own rows as each is written (before its AFTER triggers, so a RAISE(FAIL)
   there keeps the row and its count); OR FAIL (also a constraint's ON CONFLICT FAIL, RAISE(FAIL))
   sets changes() to it and adds it to total_changes, OR ROLLBACK sets 0 (vdbeHalt). The
   compiled UPDATE path now leaves FAIL and ROLLBACK to the usual way. In a trigger body each
   INSERT / UPDATE / DELETE sets changes() when done, and the caller's value comes back after the
   trigger (`run_trigger`).
3. **ALTER TABLE ADD COLUMN, as sqlite3AlterFinishAddColumn** (found while looking for the
   "CHECK with several errors", which didn't reproduce: SQLite and phai-sql both report the
   first failing CHECK in every case tried):
   - The column is read by the CREATE TABLE column grammar (its syntax errors as SQLite's:
     `DEFAULT CAST(...)`, `DEFAULT 'a' || 'b'`, two columns), then CREATE TABLE's checks: what
     SQLite finds while parsing (non-constant DEFAULT, unknown collation, generated-column
     errors) first; what it finds reading the schema back (a CHECK's or a generated column's
     expression) after its own checks, as "error in table t after add column: ...".
   - "Cannot add a NOT NULL column with default value NULL", "... with non-constant default",
     "... REFERENCES column with non-NULL default value" (foreign keys on) and "cannot add a
     STORED column" only when the table has a row (sqlite3ErrorIfNotEmpty), in SQLite's order;
     `DEFAULT NULL` is no default; a generated column is checked by its expression.
   - With a CHECK on the table, a generated NOT NULL column or a STRICT table, the rows are
     checked by quick_check afterwards: "CHECK constraint failed", "type mismatch on DEFAULT",
     "NOT NULL constraint failed", the statement undone (it used to add a column every existing
     row broke).
   - quick_check / integrity_check now check a STRICT table's types ("non-INT value in t.c",
     pragma.c's OP_IsType: a REAL column takes an integer).
4. **DEFAULT's signs** (parse.y `DEFAULT PLUS|MINUS term`): `DEFAULT -'3'`, `+'abc'`, `-x'41'`,
   `-NULL`, `-CURRENT_DATE` were syntax errors; a minus makes the value a number first
   (sqlite3VdbeMemNumerify) and nested signs and brackets are constants (`(- -5)`,
   `(-(-'7.5'))`), as sqlite3ValueFromExpr takes them (schema.rs `const_value`).
5. **'now' once per statement** (sqlite3StmtCurrentTime): one time for every 'now' of a
   statement, its triggers' included; each statement of a batch reads the clock again
   (`datetime::new_statement`, at the API's outer call and between a batch's statements).
6. **Local time from the C runtime's localtime_s** (`_localtime64_s`), as SQLite's osLocaltime
   asks it on Windows, instead of SystemTimeToTzSpecificLocalTime: it follows the TZ variable
   (checked with TZ=EST5EDT, PST8PDT, UTC0 against SQLite in the same process) and the
   runtime's rules.

Not fixed here: the equal-value pick in a compound when SQLite reads through an index depends on
the order SQLite reads rows in; it goes with the row-order work (a covering index read whole,
IN on an index, a window query's order).

Found, not changed: a batch given to `execute` is parsed whole first, so a syntax error in a
later statement runs none of it; SQLite's sqlite3_exec runs the statements before it. (An API
choice; the owner's call.)

Tests: tests/quiet_differences.rs (six tests; Pair against SQLite with integrity checks, and
'now' on ours alone: 200,000 rows and 50,000 trigger runs with one time); the whole suite
(60 test runs, all pass). sqllogictest not run (parser, exec and dml changed: run it when the
owner says). No soak needed (wal.rs, pager.rs and the B-tree writer untouched).

## 2026-12-02: ANALYZE, PRAGMA analysis_limit, PRAGMA optimize

The next item of the list the owner said to finish ("ทำให้ครบๆ เลย"). ANALYZE was refused; now
it writes sqlite_stat1 and sqlite_stat4 as SQLite 3.54.1 built with SQLITE_ENABLE_STAT4 writes
them (rusqlite's bundled build, the referee, has it). Ported from analyze.c, pragma.c and hash.c
(public domain; read in rusqlite's bundled sqlite3.c). New file src/sql/dml/analyze.rs (a module
of dml, for W's insides).

- **ANALYZE, ANALYZE main, ANALYZE [main.]table, ANALYZE index** (sqlite3Analyze): the stat
  tables made when missing (`CREATE TABLE sqlite_stat1(tbl,idx,stat)`, then sqlite_stat4), their
  rows cleared (all) or deleted for the table / index; a view gets only that. TEMP refused
  (Unsupported). changes() and total_changes() are left as they were.
- **Each index scanned in its order** (analyzeOneTable): the columns compared for a change
  (nColTest: all but the rowid; the key less one for a UNIQUE NOT NULL index; a WITHOUT ROWID
  key's all but its last), NULLs equal, by each column's collation; a one-column UNIQUE index
  stops comparing after its first non-NULL value. The indexes in the table's list as SQLite
  links them (`Info::ixs`, the WITHOUT ROWID key at `pk_at`), the stat1 line from the distinct
  counts ((K+D-1)/D, 1 for "just over one"); a table with no index (or only partial ones) gets
  its row count; an empty one nothing (a partial index gets "0 0").
- **stat4** (stat_init / stat_push / stat_get, `Accum`): 24 samples, periodic ones every
  nEst/9+1 rows, the best per prefix by repeats, ties by SQLite's pseudo-random hash (seeded
  from the column count and the entry count); each sample's row read again from the table and
  its index columns recorded (REAL columns as floats, expression columns worked out, the rowid
  or the key's columns last); a WITHOUT ROWID sample's "rowid" is its key as a record.
- **The order of the rows is SQLite's schema hash** (hash.c, `TblHash`): strHash, a bucket
  table grown to count*3 at 5 elements and over 2 per bucket, at most 64 buckets
  (SQLITE_MALLOC_SOFT_LIMIT), new elements at the head of their bucket's group. Kept in
  `Database::tbl_hash` as SQLite keeps its hash in the connection: a table or view made goes in,
  a dropped one comes out, and it is built again (sqlite_master first, then the schema in rowid
  order) after ALTER TABLE, after a rollback of a transaction that changed the schema
  (`schema_txn`, DBFLAG_SchemaChange) and when another connection changed the schema. Checked
  with 40 tables, drops, a rename and a rolled-back CREATE.
- **PRAGMA analysis_limit [= N]**: a partial scan (stat_push's skip-ahead: past the first
  column's value with OP_SeekGT, then OP_Next), the stat1 line's first number the index's size,
  no stat4 samples.
- **PRAGMA optimize[(MASK)]** (pragma.c): the tables in hash order, ordinary and not sqlite_*;
  one with an index lacking stat1 rows is analyzed when not empty, with an analysis_limit of 2000
  (0x10; scaled down past 100 B-trees); 0x10000 looks at every table and analyzes it when its
  estimated size (sqlite3BtreeRowCountEst along the first leaf's path, as a LogEst) moved
  10-fold from stat1's; 0x01 gives the ANALYZE statements instead of running them. **Refused**
  (Unsupported) where SQLite's answer hangs on its query planner having used the table's
  statistics in this connection (TF_MaybeReanalyze, set by its planner, which phai-sql hasn't):
  every index analyzed and the size moved 10-fold. Also refused after sqlite_stat1 was changed
  by a statement (SQLite goes by what it read last).

Found on the way, not fixed: NULLS (and other keywords SQLite takes as names through its
fallback list) can't be a table's name here ("near "nulls": syntax error"); noted before in
review 4's list.

The guide's WRITING.md: ANALYZE is there now.

Tests: tests/analyze.rs (five tests, Pair against SQLite, the files compared whole: indexes of
every kind and table kinds, the forms of ANALYZE and running it again, 40 tables' order,
analysis_limit, PRAGMA optimize); the whole suite (61 test runs, all pass; server_security's
5-second time limit read 6 s once while the suite ran in parallel, and passed alone and in the
next full run). sqllogictest not run (parser and dml changed). No soak needed.

## 2026-12-02: rows in SQLite's order (covering index scans, window passes); sealed sort runs

Next on the same list. Compared with SQLite in tests/row_order.rs and spill.rs's unit tests.

- **A covering index read whole** (whereLoopAddBtree's "full scan via index"): for a SELECT of
  one table that no index can seek, when an index (not partial) holds every column the query
  reads and is narrower than the table by SQLite's estimate (szIdxRow < szTabRow:
  sqlite3AffinityType's column sizes, 1 for numbers or no type, 5 for TEXT / BLOB, n/4+1 for
  CHAR(n), 1 more for the rowid, as LogEst), that index is read instead of the table, the
  narrowest, the newest on a tie. Rows without ORDER BY, DISTINCT, LIMIT, group_concat and the
  ties ORDER BY leaves now come in SQLite's order. Not for UPDATE / DELETE (SQLite's
  WHERE_ONEPASS_DESIRED; `Database::dml_pick`), nor with ORDER BY the rowid. tests/plan.rs's
  plans changed to SQLite's own (checked with EXPLAIN QUERY PLAN); tests/encrypt.rs's tamper
  check reads a column the index doesn't hold, so the table page is still read.
- **Window queries** (a real difference in values, not only order): windows alike (PARTITION BY,
  ORDER BY with their collations, the frame as sqlite3WindowUpdate fixes it for row_number,
  rank, lag ...; not the FILTER) are one pass; SQLite runs the passes from the last window's to
  the first's, each sorting stably what the one before gave out. So row_number() over ties
  follows the later windows' order, and the rows come out in the first window's order (they
  came in scan order here). `window::compute`.
- **The ORDER BY sorter's run files are sealed for an encrypted database** (blueprint 4.5's
  open item): AES-256-GCM (aes-gcm, RustCrypto) in 64 KiB chunks, a key made at random for each
  sort and kept only in memory (zeroized), a nonce per run and chunk; a run changed on disk
  fails the sort. A plain database's runs are as before. The DML row lists already stayed in
  memory for an encrypted file.

Still different (row order only, the rows right): joins (SQLite's planner may choose another
table order or a covering index for an inner table), `IN (...)` on an index (SQLite looks the
values up in sorted order), a WITHOUT ROWID table's UNIQUE index for a range, and the
equal-value pick of a compound that depends on them. Matching those means SQLite's cost-based
join planner; its own item.

Tests: tests/row_order.rs (two tests: covering scans with 22 queries, window passes with 17);
spill.rs `sealed_runs_hold_no_plain_text_and_refuse_a_change`; tests/plan.rs and
tests/encrypt.rs as above; the whole suite (62 test runs, all pass); the guide built again,
every chapter agreeing with SQLite. sqllogictest not run (exec and window changed). No soak
needed.

## 2026-12-02: sqllogictest after the four batches; NOT INDEXED and INDEXED BY followed

sqllogictest (the owner's word) after the silent differences, ANALYZE and the row order: 621 of
622 files, 6 wrong results, all in evidence/slt_lang_aggfunc.test: `group_concat(x) FROM t1 NOT
INDEXED` came back in the index's order. The parser dropped NOT INDEXED, and the new covering
scan read the index. Now `Source::Table`'s `indexed` keeps NOT INDEXED (an empty name) and the
planner follows both hints (`SrcInfo::hint`): NOT INDEXED uses no index (rowid lookups still),
INDEXED BY x uses only x and, when nothing seeks it, reads x whole (covering or not, as SQLite's
isIndexedBy does). tests/row_order.rs has them. sqllogictest again: 622 of 622 files, 210,786
statements and 5,729,093 queries, 0 wrong, 96.9 s.

tests/server_security.rs: the guest's endless query is stopped by its 5-second limit; twice,
while the whole suite ran in parallel, the stop landed past 5.5 s and printed 6 s (alone it
prints 5). The test now takes 5 or 6. The whole suite otherwise passes (62 test runs).

## 2026-12-02, night: keywords as names, timediff(), JSON5, vectors; a parameter bug found and fixed

The owner's word ("ทำต่อ", then the plan for the night).

- **Keywords as names** (parse.y's %fallback ID): OFFSET, ASC, DESC, END, NULLS, LIKE and GLOB
  were reserved here; now, like SQLite, they are names wherever its grammar has no other use for
  them (`CREATE TABLE nulls`, a column `desc`, an alias `end`, `CREATE INDEX desc ON t(asc)`).
  The places that give them meaning (ORDER BY's DESC, CASE's END, LIMIT's OFFSET, LIKE after an
  expression) look for them first. An index term that is a lone ASC / DESC is that column.
- **timediff(A, B)** (date.c's timediffFunc), "+YYYY-MM-DD HH:MM:SS.SSS", checked on 100 date
  pairs and datetime(B, timediff(A, B)) = A.
- **JSON5** (json.c): every JSON function reads it (comments,   and the Unicode spaces,
  unquoted keys, single quotes, trailing commas, hex, +, a "." with no digit beside it,
  Infinity / NaN, JSON5's string escapes) and writes it back as SQLite writes canonical JSON;
  json_valid(X, FLAGS): 1 JSON, 2 JSON5, out of 1..15 an error.
- **Vectors** (blueprint stage 7, item 2): src/sql/vector.rs, vec_f32, vec_to_json, vec_length,
  vec_dot, vec_distance_l2, vec_distance_cosine, vec_normalize (BLOBs of little-endian f32;
  sums in f64; arguments borrowed, not copied per row). Exact nearest-neighbour search is
  `ORDER BY vec_distance_cosine(emb, ?) LIMIT k` (checked against a brute force in Rust, 3,000
  vectors); the file stays SQLite's. Retrieval under the AI role keeps private columns masked
  and refuses them in conditions; reciprocal rank fusion of a keyword list and the vector order
  is plain SQL (tests/vector.rs). No benchmark yet.
- **A bug of this morning's, fixed:** the "ORDER BY before UNION" message (commit fbd5389) read
  an ORDER BY ahead and went back, numbering its `?` twice, so `ORDER BY f(x, ?)` sorted by NULL
  and `LIMIT ?` could read the wrong parameter. Pushed at the time. The parser now puts back its
  parameter count, named parameters and schema names when it goes back; tests/guide_found.rs
  `parameters_in_order_by_and_limit` compares seven such queries with SQLite.
- blueprint.md: the stage table as of tonight, stage 7 written out (FTS5, vectors, hybrid and
  rights, Thai tokenizer, and Phai AI inside SQL: ai_embed, rag_search, ai_answer through the
  `phai-ai` crate). README: the feature table.
- dist/ (not in git): phai-sql-server.exe as a preview for the owner, with Thai instructions and
  its SHA-256. phai-sql.monrak.net has no DNS record yet: the site is still to be made.

Tests: tests/names_and_dates.rs, tests/json5.rs, tests/vector.rs, guide_found's new test, the
unit test in vector.rs; the whole suite (65 test runs, all pass). sqllogictest not run (parser
changed: run it when the owner says).

## 2026-12-02, late night: the 1.0 stabilization run, a crash fuzzing found, the website

**The stabilization run (1.0's first criterion), main at a431513:**
- sqllogictest: 622 of 622 files, 210,786 statements and 5,729,093 queries, 0 wrong (113 s).
- The 10-minute soak: OK (rollback journal 27,011 commits, WAL 12,012 commits and 49
  checkpoints, SQLite writing beside it; integrity_check ok on both files).
- cargo-fuzz, 15 minutes per target: `sql` 34,880 runs, `mysql` 190,739, `sidecar` 6,501,
  nothing found. **`file` stopped after 4 minutes on a panic** (below); its crash input was not
  saved (the panic aborted with STATUS_STACK_BUFFER_OVERRUN before libFuzzer wrote it), so the
  case was rebuilt by hand.

**The crash, fixed but not yet committed:** a table leaf cell whose payload spills to overflow
pages but whose first overflow page number is 0 (a damaged file). `Tree::table_leaf_cell`
returned `ovfl == 0`, which its callers read as "the payload is all on this page", so DELETE's
scan (`dml.rs`, the `need_payload` path, taken when the table has an index) sliced past the
page's end and panicked. Now `table_leaf_cell` refuses such a cell as damaged ("an overflow
chain starts at page 0"). SQLite refuses the same statements as malformed, except a SELECT that
needs only the row's header (`length(x)` of the blob), which SQLite answers; phai-sql refuses
that one too, with the clear error, not a different answer. Test: tests/integrity.rs
`a_spilled_row_whose_chain_starts_at_page_0` (fails with the panic without the fix, passes
with it; the file has to be opened writable, which is how the fuzz target opens it).
**Not committed:** the change is in `src/file/write.rs`, so the soak must pass first, and the
machine was busy (below). Uncommitted in the tree: `src/file/write.rs`, `tests/integrity.rs`.

**The website, phai-sql.monrak.net** (commits aa6a28f, 68e0913, 3cbc31c, 1bfc8c6): `site/`, made
as phai-database-studio's site is (index.php in Thai and English, build.py, deploy.sh,
nginx.conf.example, .htaccess for Apache). What it does, how correct it is (docs/facts.md's
numbers), AI and RAG, the SQL guide at /learn/, installing the server, the Windows preview zip
with its SHA-256, download and visitor counts. The owner asked for a clear red (the logo's)
with plain greys, the family's own logos on the cards, and the Phai family apart from "More
from Monrak Net", as phai-dbstudio's site has it. `python site/build.py --local` copies it to
D:\DesktopServer\www\phai-sql (http://localhost/phai-sql/) for the owner to approve.
- DNS: phai-sql.monrak.net points at the VPS (the owner added it). The site was added in
  aaPanel (site 13, PHP 8.4) through aaPanel's own code (`panelSite.AddSite`, run with the
  panel's python over SSH), so the panel lists it. **Still to do when the owner approves:** the
  URL rewrite (nginx.conf.example into /www/server/panel/vhost/rewrite/phai-sql.monrak.net.conf),
  Let's Encrypt, then `bash site/deploy.sh`. Nothing is uploaded yet.

**Speed on the site:** the owner wants measured speed against SQLite and MySQL on the site, by
name ("ไม่ต้องห่วงกฎเดิม"), saying where phai-sql is slower that it will be made better. A run
started tonight was stopped: another session ran `cargo test --release` and a VM at the same
time (count(*) took 1,615 ms against 66 ms on the idle machine of 2026-12-01). The owner: wait for
tomorrow morning, when the machine is idle. Nothing from tonight's run is recorded.

### Next, in this order (tomorrow morning, machine idle: check tasklist first)
1. The soak, then `file` fuzzing for 15 minutes, then the whole suite, with the fix above;
   commit the fix with its test.
2. The benchmark (`bench_db 10000000`,
   `bench_write 10000000 --only sqlite --sqlite-cache-mb 8` / `--only ours` in pairs,
   `MYSQL_POOL=128M BENCH_DIR=<scratch> bash docs/bench-mysql/run.sh` three times), logs into
   docs/bench-logs/2026-12-03/ with the machine's load; docs/facts.md; a speed section on the
   site (both directions, with conditions, and "we'll make it better" where slower).
3. Show the owner http://localhost/phai-sql/; on their word: rewrite, SSL, deploy, check with curl.
4. The rest of the 1.0 criteria: Linux -shm locks and the VM tests, TLS on Linux, HeidiSQL and
   DBeaver, the Windows service and the shell, release builds. Then stage 7.

## 2026-12-03, morning: speed against SQLite and MySQL, recorded as measured

The owner: "ตอนนี้ ว่างแล้ว วัดความเร็ว เทียบ 3 database เลย", then "บันทึก ตามจริงนะ ไม่ต้องแก้ไขใดๆ".
Measured on main 25a27f8 (plus the uncommitted overflow-0 fix, which only checks a damaged
cell). Logs: docs/bench-logs/2026-12-03/ (conditions.txt has the load: CPU 3.5-17.6%, two idle
VMs of another session during the reads and the first write pair). docs/facts.md has the
tables ("รอบ 2026-12-03 เช้า"); the site has a speed section (#speed) with the same numbers, by
name, both ways, and the promise to improve where slower (site/index.php `$speed`).

- Reads, 10 million rows, against SQLite: faster 1.5-4 times on every query **but count(*)**,
  which is **3.7 times slower** (519 ms against 141 ms; 66 ms on 2026-12-01); a second run on a
  quieter machine gave the same (636 against 169). Index range about even.
- Writes, 10 million rows, against SQLite (2 pairs): insert 1.2-1.5 times faster, UPDATE 1.5-2.3,
  DELETE 2.6-4; RAM 26 MB against 16-20 MB (1.3-1.6 times more).
- Through the server against MySQL 8.0 (128 MB pool, 3 rounds): faster on all but reading every
  row (5-13% slower) and 500 single commits (about even); 26.9 MB against 38.6 MB.

**count(*)'s cause, found and not fixed (the owner: record it as it is first):** since 6db842e a
one-table SELECT may read a covering index whole in place of the table, as SQLite plans it, so
`SELECT count(*) FROM t` is planned as `Access::Index` with no bounds. The shortcut that counts
cells from the page headers (`exec.rs`, `count_only`) takes only `Access::Scan`, so it no longer
runs, and every index entry is read. The fix is to let `count_only` take an unbounded
`Access::Index` too (tried and reverted at the owner's word; not measured).

**The SQL guide in the site's look** (the owner: "ใช้ css เดียวกัน กับ phai-sql"): examples/learn/learn.css
takes site.css's red (#e11d2e), cool greys, font stacks (IBM Plex Sans Thai / JetBrains Mono
first), inline code in the site's soft red and 10px corners; the layout stays Phai Studio's help.
Dark mode in the same red on cool dark greys. Rebuilt with `--example learn` (75 pages).

**The name on the web is "Phai SQL"** (the owner: "เปลี่ยน phai-sql เป็น Phai SQL ทั้งหมดเลย ... หมายถึงในเว็บ"):
site/index.php, the guide's chapters (docs/learn/src), its badge and footer (examples/learn.rs),
WRITING.md; "PhaiSQL Server" on the site became "Phai SQL Server". Left as they are: the domain
phai-sql.monrak.net, file names (phai-sql-0.1.0-windows-x64.zip), commands (phai-sql-server.exe),
inline code and code blocks, the crate and the repository.

### Next, in this order
1. The soak, `file` fuzzing, the suite; commit the overflow-0 fix (src/file/write.rs,
   tests/integrity.rs, still uncommitted).
2. Show the owner http://localhost/phai-sql/ (speed section added); on their word: rewrite, SSL,
   deploy.
3. When the owner says: the count(*) shortcut above, then measure again and update facts.md and
   the site. Then reading every row through the server, index ranges, RAM while writing.
4. The rest of the 1.0 criteria, then stage 7.

## 2026-12-03, morning: phai-sql.monrak.net is live; two crashes on damaged files fixed

**The website is up** (the owner: "อัพขึ้น เว็บเลย phai-sql.monrak.net เลย"):
- The URL rewrite (site/nginx.conf.example) in /www/server/panel/vhost/rewrite/phai-sql.monrak.net.conf,
  nginx tested and reloaded; aaPanel's default index.html removed.
- Let's Encrypt through aaPanel's own code, as phai-dbstudio's (`acme_v2().apply_cert_api`, HTTP
  check, then `panelSite().SetSSL` and `HttpToHttps`): issuer Let's Encrypt YR2, valid to
  2 Mar 2027, aaPanel renews it.
- `bash site/deploy.sh`. Checked with curl: http 301 to https; /, ?lang=en, /learn/ pages, assets
  200; release.json, storage/, nginx.conf.example and unknown paths 404; /download/server 302 to
  the zip, whose SHA-256 is the page's (a505806...). The two test downloads were taken off
  storage/counts.json (3 to 1).
- The name on the web, the guide and README is "Phai SQL" (the owner); GitHub's About has a
  description and https://phai-sql.monrak.net (`gh repo edit`). README links the site and the guide
  there (GitHub shows the guide's HTML as source). A GitHub link in the site's menu, hero and footer.

**Two crashes on damaged files, fixed** (both found by the `file` fuzz target, both in
`src/file/write.rs`, both now refused as damaged where they used to panic):
1. A spilled row whose overflow chain starts at page 0 (last night's; see the section before).
2. A leaf whose cells overlap (a cell claiming more payload than it has, running over the cells
   next to it). DELETE's scan rewrites a leaf from the cells it keeps (`write_table_leaf_spans`),
   trusting they fit because the page held them; overlapping, they do not, and the rewrite sliced
   outside the page. Now the rewrite counts the cells first and refuses with "the cells of a leaf
   overlap: they do not fit on its page". SQLite refuses the same DELETE as malformed; the
   statements that touch one cell (DELETE by rowid, UPDATE of one row) run on both, as before.
   Test: tests/integrity.rs `cells_that_overlap_on_a_leaf` (panics at write.rs:1803 without the
   check, as the fuzzer did).

Checks with both fixes: the 10-minute soak OK (rollback 10,407 rows, WAL 11,757 commits and 48
checkpoints, integrity_check ok on both), `file` fuzzing 15 minutes, 149,047 runs, nothing found;
the whole suite passes (65 test binaries ok). The first run of these (with fix 1 only) passed
the soak and the suite but found crash 2 after 4.5 minutes of fuzzing. sqllogictest not run
(nothing that decides a query's result changed).

### Next, in this order
1. When the owner says: count(*)'s shortcut (the 2026-12-03 speed section), measure again,
   update docs/facts.md and the site.
2. The rest of the 1.0 criteria: Linux -shm locks and the VM tests, TLS on Linux, HeidiSQL and
   DBeaver, the Windows service and the shell, release builds. Then stage 7.

## 2026-12-03, night: Gemini's speed work, merged (the good parts)

Gemini (Antigravity, "Gemini 4 Carbon") worked on speed in a copy,
`D:\Project.Rust\phai-sql-gemini-carbon` (branch `gemini-carbon/speed`, never committed) and ran
out of its quota before finishing. The owner: merge what is good, leave what is not. Its raw
benchmark logs are in `docs/bench-logs/2026-12-03-gemini-carbon/` (UTF-16, as PowerShell wrote
them; the machine was busy, CPU 1-35%, so only ratios within one run mean anything).

**Taken:**
- `count(*)` with no WHERE planned as an unbounded covering-index scan now takes the
  count-from-page-headers shortcut (`exec.rs`, `count_only` accepts `Access::Index` with no
  bounds and counts the planned index). This is the "count(*) 3.7x slower than SQLite" of
  docs/facts.md. In Gemini's runs: 121-176 ms against SQLite's 452-609 ms. Partial indexes are
  never planned, so they can't be counted by mistake.
- `count(*)` over an index range: `Scan::count_index_range` (btree.rs) counts a whole leaf from
  its cell count when its first and last cells are both in the range (entries are in order, so
  every cell between is too), checking cells one by one only on the leaves at the ends.
  Index-range scans that return rows go through `Scan::for_each_index_payload`, which reads a
  leaf's cells in place. "Names in a range": 0.3-0.6 ms against SQLite's 4-19 ms.
- `Scan::decode_rowid`: a lookup by rowid that reads cached pages in place (no frame stack, no
  page clones); falls back to `lookup` for overflow pages and for tables with generated columns.
- `seek_index` compares local payloads in place.
- `Database::query_each_rows` and `last_select`: the last SELECT run is kept with its schema
  cookie and run again without looking it up (cleared wherever the plans are).
- `CorePlan.scratch`: the row and result buffers are reused between runs of a plan; a result that
  is a run of the row's own columns is sent as a slice of the row.
- The server: packets are written straight into the send buffer (`write_ok`, `write_eof`,
  `write_col_def`, `write_text_row`, `write_binary_row`; flushed at 256 KB), the command packet's
  buffer is reused, and a prepared statement that is one INSERT/REPLACE/UPDATE/DELETE without
  RETURNING, or one SELECT on tables, runs on a short path (its column definitions kept with the
  schema cookie and the USE count; parameters decoded into the kept values). Roles still hold:
  they are set on the Database at USE. A test (`zero_alloc_packets_match_reference_bytes`) checks
  the new writers send the same bytes as the old ones. Through PHP against MySQL 8.0, "read
  every row" went from 5-13% slower than MySQL to a little faster (0.118-0.148 s against
  0.143-0.174 s).
- `dml.rs`: UPDATE's and DELETE's queued index changes are 12 bytes each instead of 24.
- `docs/bench-mysql/run.sh` runs the server of the checkout it is in (`PHAI_BIN` to choose).

**Fixed before merging:** `for_each_index_payload` and `count_index_range` took any cell whose
first byte is under 0x80 (a payload of at most 127 bytes) as wholly on its page. On 512-byte pages
an index cell keeps at most 102 bytes on the page, so entries of 103-127 bytes spill: they were
read wrong, and DELETE reported "a payload runs past its page". tests/write.rs
`random_changes_on_small_pages` failed in Gemini's copy; both now check `max_local` as the other
paths do.

**Left out:**
- The smaller flush point for UPDATE's and DELETE's queued index changes (980,000 bytes instead
  of 1,572,864) and fewer kept page buffers in the pager (64 instead of 512). They lowered the
  Rust heap during UPDATE (13-15 MB against 18), but in Gemini's 10-million-row runs our writes
  slowed more than SQLite's did on the same busy machine (UPDATE 33-54 s against 17-20 s before;
  SQLite 46-51 s against 30-39 s), so ours went from 1.5-2.3x faster to between 6% slower and
  1.4x faster. Not proven either way; left out until measured on an idle machine. With them out,
  `pager.rs` is unchanged, so no soak was needed.

Tests: tests/speed_gemini_carbon.rs (count(*) unbounded, NOT INDEXED, INDEXED BY; index ranges
of 0, a few, one leaf and many leaves, strict and not, with NULLs; rowid lookups of rows with
overflow and of rows from before an ALTER TABLE ADD COLUMN; IN lists; UPDATE and DELETE over
many index entries). The whole suite passes (66 test binaries ok, random_changes_on_small_pages
included). sqllogictest not run (exec.rs changed, so
it should be, when the owner says).

### Next, in this order
1. On an idle machine: bench_db and bench_write at 10 million rows, and the server against MySQL;
   then docs/facts.md and the site (count(*) and index ranges are now faster than SQLite).
2. Then, measured the same way, whether the smaller index-change flush point is worth keeping.
3. sqllogictest, when the owner says.
4. The rest of the 1.0 criteria: Linux -shm locks and the VM tests, TLS on Linux, HeidiSQL and
   DBeaver, the Windows service and the shell, release builds. Then stage 7.

## 2026-12-03, night: measured again on an idle machine (after Gemini's merge)

The owner closed everything else ("ตอนนี้ ฉันปิดหมดทุกอย่างแล้ว วัดใหม่ได้"). main f47b2d7, one run
21:45-22:13, CPU 4% at the start and 4-8% through the writes. Raw logs:
docs/bench-logs/2026-12-03-night/. Written into docs/facts.md (a new "รอบ 2026-12-03 คืน" section;
the morning one stays, marked as what the site still shows) and on top of
docs/compare-3-databases.md.

- 10 million rows, reads: phai-sql faster than SQLite in every query; count(*) 0.3x (was 3.7x
  slower in the morning), names in a range 0.06x (was 1.0-1.1x).
- 10 million rows, writes (8 MB cache both, 2 pairs): insert 1.2-1.4x faster, UPDATE a tenth
  2.3-2.4x, DELETE a tenth 3.5-4.3x; peak memory 26 MB against SQLite's 16-20 MB. So the slower
  writes in Gemini's busy-machine logs were the machine: with Gemini's write tweaks left out,
  writes are where they were.
- 100,000 rows, same work: embedded phai-sql beats SQLite in 8 of 9 (loses 500 single-row
  commits, 1.3x, in WAL); lookups by id in WAL now 1.2x faster (were 2.9x slower on 2026-11-30).
  PhaiSQL Server beats MySQL 8.0 in 8 of 9 (single-row commits 4-16% slower); "read every row" now
  1.3-1.7x faster (was 5-13% slower).

**The site, 2026-12-04 (the owner: "เอาขึ้นเลย"):** site/index.php `$speed` has the night's numbers
(10M reads and writes against SQLite, the server against MySQL), and the promise now names only
single-row commits through the server and RAM while writing. Checked at http://localhost:8792
(both languages; `.claude/launch.json` has a "site" entry for it), then `bash site/deploy.sh`;
curl: / and ?lang=en 200 with the new numbers, the old ones gone, /learn/ 200. The download
zip is the same as before (SHA-256 a505806...): the server in it is not rebuilt.

**The server download rebuilt, 2026-12-04 (the owner: "build ใหม่ เสร็จแล้ว deploy ให้ฉันเลย",
"ทั้ง github และ monrak"):** dist/phai-sql-preview-windows/phai-sql-server.exe is now the release build of
f47b2d7 and after (SHA-256 cad8154...; SHA256SUMS.txt and the date in อ่านก่อน.txt updated). Tried
before shipping: --set-password, --listen, MySQL 8.0's mysql client (--get-server-public-key, as
caching_sha2 over plain TCP needs) made a database, a table, Thai rows (utf8mb4 client: the
bytes come back e0b984e0b89ce0b988; a client left on the console's code page sends '???', as it
would to MySQL), count(*), VERSION() 8.0.27-PhaiSQL-0.1.0; SQLite's integrity_check ok on the
file. Deployed: the zip on phai-sql.monrak.net is 2,204,869 bytes, SHA-256 04af28d..., the same
through /download/server and on the page. On GitHub: main pushed, and a pre-release
v0.1.0-preview with the same zip.

**sqllogictest, 2026-12-04 (the owner: "ทำเลย"):** on main 7f30d70 (Gemini's speed work in): 622 of
622 files clean, 210,786 statements and 5,729,093 queries, none failed, 1,466,249 skipped (other
engines' records, as before), 62.1 s.

**Encryption checked, 2026-12-04 (the owner asked whether it is done right):** read crypt.rs,
keyslots.rs, spill.rs and the pager's sub-journal, and Phai Database Studio's engine.rs, slots.rs,
saved.rs. SQLCipher 4's codec from RustCrypto (AES-256-CBC per page with a random IV, HMAC-SHA512
over each page checked before it is read, PBKDF2-HMAC-SHA512 256,000 rounds); only page 1's 16-byte
random salt is in the clear. Journal, WAL and sub-journal pages go out encrypted; sort runs are
sealed with AES-256-GCM under a key made for that sort; an UPDATE's/DELETE's row list stays in
memory for an encrypted file; the temp database is in memory. Studio keeps a file's password in
its saved connections under DPAPI and slot-unlocked keys in memory for the run only.
New test tests/encrypt.rs `nothing_in_the_clear_on_disk`: secrets, table and column names absent
from the file, from the -journal of an open transaction bigger than the cache, and from a sort's
runs on disk while its rows are read; plain SQLite says "not a database"; no key or a wrong one
opens nothing; a plain file as the control does show the words. tests/sqlcipher.rs ran against
DB Browser's sqlcipher.dll (not skipped): 5 passed.

**"Stolen, and still unreadable" on the site and README, 2026-12-04 (the owner: point it out clearly,
on the web and GitHub):** a #secure section right under the hero (site/index.php `sec*` strings, Thai
and English; a Security link in the menu), six cards (not even the table names; one wrong
character; one changed bit; nothing leaks beside it; a password for each person; proved by
tests) and a note with the limits: encryption is per file, the preview server can't open encrypted
files yet, a lost password without a recovery key is lost, the size shows, it guards a file taken
away, not a computer with the database open. Worded "stolen, still unreadable", not "can't be
stolen": a file can be copied. README has the same section in both languages and the tagline
says it. The menu no longer wraps in English: links keep to one line, lose their icons below
1240px and Learn/Install (repeated by the hero's buttons) go below 1060px (checked at 800-1440px,
both languages). Deployed and checked with curl.

**Encrypted databases through the server, steps 1-3 (the owner: "ใช้ได้ ทำเลย" to docs/server-encryption.md),
2026-12-04:** `src/server/keys.rs` holds the file keys of unlocked databases in memory, by file
(lower-cased on Windows, whose names ignore case), shared by every connection, wiped on LOCK; `USE`
and `SHOW TABLES FROM` open through it (`open_db` in session.rs: a locked one is error 3185 saying who
unlocks it). A file under one password (no slots) is unlocked once: its PBKDF2 worked out here
(`Codec::raw_key`, new) and the raw key kept, so a USE pays no PBKDF2. The server's own slot is a
Windows-user slot (DPAPI) named `PhaiSQL Server: COMPUTERccount` (`server_slot_name`, from
COMPUTERNAME/USERNAME), and it opens with that slot only (`KeySlots::unlock_windows_user_named`,
new; `add_windows_user` now replaces a slot of the same name): never with a person's Windows slot,
so a server run under a person's account still waits to be unlocked. Not a new slot kind, because
Phai Database Studio matches SlotKind exhaustively (key_slots_window.rs `kind_word`): a new kind
breaks its build. The statements (owner only; with a password or recovery key only inside TLS or
from this computer, never logged, never prepared): PHAI CREATE DATABASE x ENCRYPTED PASSWORD,
UNLOCK ... PASSWORD / RECOVERY KEY, LOCK (refused while the server's slot is there: it would open
again at the next USE), ALTER ... REMEMBER KEY / FORGET KEY, SHOW ENCRYPTION; docs/dialect.md has
them. information_schema lists a locked database with DEFAULT_ENCRYPTION YES and nothing inside.
Known limit: LOCK stops new opens; a connection that has the database open keeps it until it
switches or leaves.
Tests: tests/server_encryption.rs with MySQL 8.0's mysql client: create, the recovery key's form,
owner-only, syntax, locked (3185, information_schema, SHOW ENCRYPTION), a wrong password, the
password, the recovery key, `USE SALARY` for salary, REMEMBER/LOCK refused/FORGET/LOCK, the
server's slot opens the file and a slot of another name doesn't, nothing in the clear in the file
and its -wal, plain SQLite can't read it, a decrypted copy passes SQLite's integrity_check with
the rows; a file under one password (wrong password, no recovery key, REMEMBER asks for slots, a
plain database refused); from this computer's network address (not 127.0.0.1) outside TLS a
password is refused (3159) and LOCK is taken. Unit test: loggable hides PHAI statements with a
password.
Step 4 (Linux) waits: it needs a new slot kind (a key file), so Phai Database Studio's `kind_word`
must learn it first (the owner or Studio's session).

**Released, 2026-12-04 (the owner: "ปล่อยเลย", "และเขียนมีอะไรใหม่ ใน phai sql ด้วยนะ"):** the server rebuilt
into dist (exe SHA-256 cf1b452...), อ่านก่อน.txt with a section on encrypted databases; tried
before shipping (PHAI CREATE ... ENCRYPTED, a Thai row, LOCK, 3185, UNLOCK, SHOW ENCRYPTION, no
Thai in the file). CHANGELOG.md (new, Thai and English, 30 Nov - 4 Dec), linked from README's top;
the site has a "มีอะไรใหม่ / What's new" section under the hero (six dated cards, a link to the
CHANGELOG; not in the menu, which then no longer fits in English at 1280-1440px) and its
security note now says the server opens encrypted databases on Windows, not yet on Linux.
Deployed (zip 2,245,985 bytes, SHA-256 041f52f...; checked through /download/server and on both
pages), pushed, GitHub pre-release v0.1.0-preview.2 with the zip.

### Next, in this order
1. Step 4 of docs/server-encryption.md (Linux) once Phai Database Studio knows a key-file slot
   kind (its key_slots_window.rs `kind_word`). Keep CHANGELOG.md and the site's news up to date
   with each release.
2. Whether Gemini's smaller index-change flush point (980,000 bytes) and fewer pager buffers are
   worth it: bench_write 10 million both ways on an idle machine.
3. Single-row commits, where both SQLite and MySQL are a little ahead.
4. The rest of the 1.0 criteria: Linux -shm locks and the VM tests, TLS on Linux, HeidiSQL and
   DBeaver, the Windows service and the shell, release builds. Then stage 7.

## 2026-12-04, morning: Phai SQL Server for Linux (x86_64), installed as a service; the macOS plan

The owner: "เริ่มตามลำดับที่เสนอ" (1. Phai SQL on Linux, 2. macOS, written as a plan only: "เขียนเป็น
แผนไว้ ยังไม่ทำนะ", 3. phai-ui's Wayland backend in Phai Studio, 4. Phai Desk's agent, 5. macOS UI).

**macOS: docs/macos.md** (commit 2d1a0d7), a plan, nothing built: what the unix code needs there
(POSIX locks and SQLite's inode table, F_FULLFSYNC under PRAGMA fullfsync, the stack check, key
slots), building on GitHub Actions or a Mac, giving it out unsigned, done when.

**Linux: packaging/linux/** (new, tracked; dist/ is not):
- `make.sh` builds `phai-sql-server` for x86_64-unknown-linux-musl (one static file; linked by
  rust-lld, which comes with Rust: `CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld`) and
  packs dist/phai-sql-<v>-linux-x86_64.tar.gz with root-owned entries and unix modes (Python's
  tarfile: Windows carries no modes).
- `install.sh` (as root): the program to /usr/local/bin, a system user phai-sql (useradd, or
  Alpine's adduser), /var/lib/phai-sql mode 700, the first admin password asked on the terminal
  (not echoed), and the service: systemd (`phai-sql.service`, hardened: ProtectSystem=strict,
  only the data folder writable, RuntimeDirectory for the socket) or OpenRC (`phai-sql.initd`,
  supervise-daemon, log /var/log/phai-sql.log). Settings in /etc/default or /etc/conf.d
  (`phai-sql.conf`: 127.0.0.1:3306 and /run/phai-sql/phai-sql.sock). `--remove` keeps the data.
- `อ่านก่อน.txt`, the Thai readme. packaging/windows/อ่านก่อน.txt keeps the Windows one in git.

**Tested in the VM Phai-Server-Test (Phai Suite's, Alpine 3.24, OpenRC)**, from a snapshot taken
first and restored after (the VM is as it was; its MariaDB was stopped, so 3306 was free):
install with the password typed (hidden), the service started as user phai-sql; PHP mysqli over
TCP and the socket, PDO over the socket, Thai text, a wrong password refused; restart and reboot
(the data back, integrity_check ok); `--remove`, then a reinstall keeping the data; encrypted
databases (PHAI CREATE DATABASE ... ENCRYPTED PASSWORD; no plain text in the file; locked after a
restart until UNLOCK ... PASSWORD; REMEMBER KEY refused: Windows only).
**Not tested:** the systemd path (no systemd VM here: the site and readme say so); the unix
locks under tests/concurrency.rs and tests/wal.rs (cargo can't build rusqlite's C for Linux here;
running the suite in a VM needs Rust installed in it, a download to ask for); aarch64.
- Alpine's `mysql` / `mariadb` client cannot log in: it lacks the caching_sha2_password plugin
  (the readme says so). PHP works.
- The VM's SSH host key on 2223 differs from the one in ~/.ssh/known_hosts (the VM was rebuilt?):
  a separate known_hosts in the scratchpad was used; the user's file was not changed.
- Four compiler warnings on musl (libc::time_t deprecated, two unneeded `mut`, an unused variant
  in session.rs): harmless, not changed (another session works in src/server).

**The site:** a Linux card in Download (/download/linux, counted with the others), "On Linux" in
Install, "Windows · Linux" in the hero; the Windows card no longer promises Linux. build.py adds
the tar.gz and `release.linux` when dist has it.

**TLS on Linux: a choice for the owner** (written as a proposal, nothing downloaded): rustls with
(a) `rustls-rustcrypto` keeps the rule "cryptography from RustCrypto only" and all-Rust, but is a
pre-release (0.1.0-pre.0); (b) ring or aws-lc-rs, mature, but not RustCrypto (C and assembly);
(c) the system's OpenSSL, not Rust. Recommended: (a), behind `--tls-cert/--tls-key` (PEM), with
the Windows SChannel path unchanged, tested against PHP and MySQL 8's client.

**Note:** another session commits to this same checkout (this morning: server encryption,
CHANGELOG, the site's What's new and security sections, the Windows zip 041f52f). Commit only your
own files; the site build includes theirs.

## 2026-12-04, late morning: TLS from PEM files on every system (rustls with RustCrypto)

The owner chose option 1 ("Go with option 1 ... ทำไมเราต้องไปใช้ open ด้วยล่ะ ในเมื่อเรามีของดีที่เป็น
rust อยู่แล้ว"): rustls for the protocol, RustCrypto for the cryptography; all Rust, so the static
Linux build still links with rust-lld alone, with no C compiler.

**What was done**
- `src/server/pem_tls.rs`: `Identity::from_pem_files(cert, key)` (a chain, then a PKCS #8, SEC1
  or PKCS #1 key), `accept()` finishing the handshake before anything is read, `TlsStream`
  (close_notify on drop, written only), `cipher()` giving MySQL's Ssl_version / Ssl_cipher with
  IANA names. `Config.pem_tls`, `Stream::Pem`; taken before SChannel when both are given.
- `phai-sql-server --tls-cert <pem> --tls-key <pem>` on every system; `--tls-pfx` (SChannel)
  unchanged on Windows; `--require-tls` takes either.
- **The provider, reviewed** (a separate agent read all 1,699 lines of rustls-rustcrypto
  0.1.0-pre.0, 2026-12-04): suites AEAD only, nonces and PRF/HKDF right. Two gaps closed in our
  `provider()`: the TLS 1.2 ChaCha20 suites are left out (its decrypt subtracts the tag length
  before checking the record is that long, chacha20.rs:186: a panic with overflow checks on),
  and AES-GCM keys are limited to 2^24 records (RFC 8446 5.5; the crate leaves u64::MAX, so
  rustls would never renew a long connection's key). Left as they are (low): no all-zero check of
  the X25519 secret, compressed P-256/P-384 points accepted, client certificates never verified
  (we don't ask for them). The crate's README says "do not use in production": the feature is
  opt-in and the release is a preview.
- **A bug found in the VM and fixed**: under `--require-tls` a login over the unix socket was
  refused with 3159; MySQL's require_secure_transport takes a socket (session.rs, test
  `the_socket_under_require_tls` in tests/server_socket.rs, unix only).
- packaging/linux: phai-sql.conf shows the TLS arguments; the readme has a TLS section; the
  site's Linux card says TLS from PEM files. README, blueprint, facts.md updated.

**Downloads (approved 2026-12-02, "a TLS crate for Linux")**: rustls 0.23.48 (Apache-2.0 / ISC /
MIT), rustls-rustcrypto 0.1.0-pre.0 (MIT / Apache-2.0, pinned with `=`), and what they bring,
all final releases: aead 0.6, aes-gcm 0.11, chacha20poly1305 0.11, digest 0.11, hmac 0.13, sha2
0.11, ecdsa 0.17, p256 / p384 0.14, rsa 0.10, ed25519-dalek 3, x25519-dalek 3 (BSD-3-Clause),
der 0.8, pkcs8 0.11, sec1 0.8, getrandom 0.4, rustls-pki-types 1.16 (MIT / Apache-2.0). No ring,
no aws-lc, no C. (Cargo also fetched the windows_* platform crates the lock lists.)

**Tests**
- tests/server.rs `tls_from_pem_files` (Windows here; skipped without the tools): an RSA key and
  an ECDSA P-256 key in SEC1; `mysql --ssl-mode=VERIFY_IDENTITY` TLS 1.3, `--tls-version=TLSv1.2`
  an ECDHE suite and no ChaCha20, a plain login refused (3159); PHP mysqli verifying the
  certificate and PDO, a 2.85 MB value back the same; integrity_check. Not skipped (checked).
  The SChannel test `tls` still passes.
- In the VM Phai-Server-Test (Alpine 3.24, from a snapshot, restored after): the package
  upgraded over the old install (settings kept), PHP mysqli verifying an ECDSA certificate:
  TLSv1.3 TLS_AES_256_GCM_SHA384, 2.85 MB back the same; plain TCP refused (3159); the socket
  logs in.
- The whole suite: 67 test programs ok (`cargo test --offline --release`). sqllogictest not run
  (nothing that decides a query's result changed). No soak (wal, pager, write, autovac untouched).

### Next, in this order
1. Push (the owner says when): the Linux commits and this one are local.
2. Phai Studio's Wayland backend for phai-ui (item 3 of the owner's order): a request in
   phai-studio/docs/requests.md exists (item 5); that work belongs to Studio's repository.
3. The rest: systemd tested on a systemd distribution, the unix lock tests run on Linux (Rust
   in a VM: a download to ask for), aarch64.

## 2026-12-04, afternoon: Phai Studio's phai-data opens files with phai-sql; `gives_rows`

The owner asked which Phai projects still use a database from outside, then: "เข้าไปแก้ที่ repo ของ
phai studio เลย ให้ใช้ phai sql เป็นหลัก".
- **Where each stands (2026-12-04):** Phai Database Studio and Phai Studio opened files with
  phai-sql already, but only by setting it themselves; phai-data's default was the SQLite library
  (rusqlite). Phai Suite's image still installs MariaDB for Phai ERP (phai-os blueprint ก8: to be
  phai-sql later), and Phai Desk's PHP_Server talks to MySQL. GitHub release downloads so far: 3.
- **phai-studio (its own commit and HANDOFF):** phai-data's default file engine is phai-sql; the
  SQLite library is only its tests' referee; Studio's own adapter removed.
- **Here: `phai_sql::gives_rows(sql)`** (src/lib.rs), whether one statement gives rows, decided
  by the parser as `sqlite3_column_count` is: SELECT (with WITH), VALUES, SHOW, PRAGMA, and
  INSERT / UPDATE / DELETE with RETURNING; everything else, `WITH ... INSERT` among them, is a
  change. phai-data's adapter guessed by the first word and ran `WITH RECURSIVE ... INSERT` as a
  query. Doc test with 9 cases. Phai Database Studio's engine.rs still guesses (its session's).
- Nothing that decides a query's result changed: sqllogictest not run; no soak (no file code).

## 2026-12-05, midday: Gemini's speed work in phai-sql-fast, checked

The owner had Gemini (Antigravity, "Gemini 4 Carbon") make phai-sql faster in a copy,
`D:\Project.Rust\phai-sql-fast` (cloned from main 785c4ba). Its quota ran out after the code and
its tests, before the suite, the soak or any record. Claude checked it and committed it on the
branch `speed/fast-clone` of that copy; the owner said to merge it, and main took it as a
fast-forward (8dc8d83), the same files the suite and the soak passed on.

**What changed (Gemini's)**
- WAL (`src/file/wal.rs`): the wal-index block last written is kept, with the wal-index header it
  matches (`idx_block`, `idx_hdr`), between transactions; a commit writes only the page-number and
  hash-slot ranges it changed to the -shm, not the whole 32 KB block; the block is dropped when
  the header differs at the start of a write (another writer, a checkpoint's restart), on a
  rollback, an error or a discarded spill. Without a spill the transaction's page map is built
  from the pages after the write, not kept on the way. Backfill reads the kept block when it
  matches.
- Pager (`src/file/pager.rs`): a commit, and a read whose WAL didn't change, no longer count as a
  change of shape, so the append and index hints live on between transactions. Another program's
  change still counts: in rollback mode through `reset` (the change counter), in WAL mode through
  `changed()`.
- UPDATE of every row (`src/file/write.rs` `balance_table_leaf_spans`, `src/sql/dml.rs`): when a
  rebuilt leaf splits and the parent is spliced in place, the scan goes on at the right new leaf
  instead of walking down from the root.
- INSERT's CHECKs (`src/sql/dml.rs` `FastColCheck`): `length(c) <= N`, `length(CAST(c AS BLOB))
  <= N`, `c IS NULL OR typeof(c) = 'integer'` (with `AND c >= 0` or `AND c BETWEEN a AND b`) are
  tested in Rust; any other CHECK keeps the compiled SELECT. The fast INSERT keeps an index hint
  per index (`ix_hints`, `insert_entry_hinted`).
- Records (`src/file/record.rs`): encoding of up to 16 values in UTF-8 in one pass; `each_raw`
  and `int` read one-byte serial types and fixed integer sizes directly.
- `Database::query` runs a kept SELECT plan (`last_select`, as `query_each_rows` already did)
  without the column-name round trip; the -shm head copied 8 bytes at a time; `file_len` without
  a heap allocation for paths under 260 UTF-16 units; the database header changed in place
  (`pager.modify`); the journal's buffer sized to the part.

**Checked (Claude)**
- tests/speed_fast_clone.rs (Gemini's, 4 tests): CHECK edges and errors against SQLite, 240
  single-row WAL commits interleaved with SQLite's writes, rollbacks and checkpoints, UPDATE's
  leaf splits, the server's errors over the MySQL protocol.
- tests/review_fast_clone.rs (new, 4 tests): FastColCheck on odd values against SQLite (Thai,
  NUL inside text, numbers and reals under length(), NUMERIC/REAL/ANY/TEXT affinity before the
  check, an empty BETWEEN, a negative limit), every ON CONFLICT verb with a CHECK in single and
  multi-row INSERTs and OR ROLLBACK in a transaction; two phai-sql handles and SQLite adding rows
  to one indexed file by turns, in rollback mode (with DELETE and UPDATE between) and in WAL mode
  (RESTART and TRUNCATE checkpoints between): the count by the table and by each index the same,
  integrity_check ok.
- The whole suite: 69 test programs, 382 tests, 0 failed (`cargo test --offline --release`).
- The soak, 10 minutes: SOAK OK (rollback 10121 rows, WAL 19041 rows, integrity_check ok both).
- sqllogictest not run (exec and dml changed: the owner says when).

**Speed** (`bench_same_work ours 100000`, main and this branch by turns, 3 pairs each mode, best
of each; the machine had other sessions open, so the spread between runs was 20-50%). Only one
difference stood clear of the spread: WAL, 500 single-row commits, 0.197-0.221 s on main against
0.123-0.174 s here (every run faster). The rest (bulk insert, lookups, GROUP BY, read, UPDATE,
DELETE) moved both ways inside the noise. Not written into docs/facts.md: to be measured on an
idle machine first.

### Next, in this order
1. Push when the owner says (main is ahead of origin by this commit).
2. Measure on an idle machine (bench_same_work and bench_write, both sides by turns) before any
   number reaches facts.md or the site.
3. sqllogictest when the owner asks.

## 2026-12-05, afternoon: Gemini's speed work measured on a quiet machine

The owner asked for the numbers against SQLite and MySQL, then whether the work is better than
before, and said to record them in docs/facts.md only (not the site). Logs:
docs/bench-logs/2026-12-05/; the section "รอบ 2026-12-05 บ่าย" in facts.md.
- **Against SQLite (embedded, 3 pairs):** WAL wins 8 of 9, rollback 7 of 9; single-row commits
  now even with SQLite in WAL (0.055 / 0.053 s; on 2026-12-03 night 1.3 times slower). RAM still
  24% more.
- **Against MySQL 8.0 (server, 3 rounds):** wins 8 of 9; single-row commits faster in every round
  (also in the 3 slow-machine rounds); the bulk insert mixed (one round lost).
- **Old (785c4ba) against new (07a1fb0), 2 x 4 pairs:** no clear difference. With the old run
  first in each pair the old looked 5-15% faster; with the new first, the new looked 0-18%
  faster. The midday claim (WAL single-row commits 20-40% faster, measured beside other sessions)
  did not hold: 5-12% on the quiet machine, inside what this machine can tell apart. One small
  thing seen both ways: count/sum/avg in rollback mode 0.016-0.017 old, 0.019-0.020 new.
- The first set measured right after the owner closed everything ran 2-3 times slower on both
  sides; kept as *-slow-machine.txt, not used in the tables.

### Next, in this order
1. Push when the owner says.
2. If speed is to be argued from Gemini's work: find what costs the 3 ms in count/sum/avg
   (record.rs's each_raw grew a lot), and measure with the order of each pair alternating.
3. The site still shows 2026-12-03 night's numbers (the owner said facts.md only).

## 2026-12-05, evening: `Database::restore_from`, a backup restored into an open database

The owner chose it from the list of work that needs neither a quiet machine nor a VM ("เริ่ม
restore_from"). Phai Database Studio asked for it (its ENGINE-NEEDS.md item 2): its Restore
replaces the file, so it must refuse while any program has the file open, and between its check
and the rename another program could open it.

**What was done**
- `Database::restore_from(&self, src: &Database) -> Result<()>` (src/database.rs, after
  `backup_to`): every page of `src` written over this database as one write transaction through
  the pager (journaled, or into the WAL), as SQLite's `sqlite3_backup_step` does with an open
  destination (backup.c, read in the bundled sqlite3.c). As SQLite: page 1 is `src`'s with the
  size, this file's schema cookie plus one (`sqlite3BtreeUpdateMeta(pDest, 1, iDestSchema+1)`),
  and the WAL mark 2/2 when this file is in WAL mode (`sqlite3BtreeSetVersion`); otherwise the
  mark is `src`'s, as SQLite leaves it. The change counter is `src`'s plus one (the commit counts
  from the page it writes). The file is cut to `src`'s size (`set_page_count` first, as VACUUM's
  shrink); the lock page skipped. `src` is read under one read lock, dropped before the commit.
  This connection's schema is read again; other connections see the cookie change.
- Refused: this connection inside a transaction or with a statement running ("destination
  database is in use", SQLite's words in sqlite3_backup_init), `src` writing (Busy), `src` being
  this connection ("source and destination must be distinct"), a WAL file with another page
  size ("attempt to write a readonly database", SQLite's SQLITE_READONLY). Error::Unsupported
  where SQLite would go on but phai-sql can't do it exactly: another page size in rollback mode
  (SQLite changes the page size and writes the file directly), another number of reserved bytes
  (one file encrypted, the other not), another text encoding (unless this file has none yet), an
  empty source.
- Encrypted files: pages pass through the pagers in plain form, so each file keeps its own key
  (restoring one encrypted file into another under a different key works).
- Cargo.toml: rusqlite's `backup` feature in dev-dependencies (a switch of the crate already
  there; nothing downloaded), for the tests' referee.

**Tests: tests/restore.rs (5)**
- `the_same_as_sqlite_backup`: WAL / rollback for each side, the source larger and smaller:
  phai-sql's restore and SQLite's backup into copies of the same file give the same rows, the
  same WAL mark, page count and schema cookie, the same size after a checkpoint; integrity_check.
- `other_connections_see_old_or_new`: WAL: a SQLite reader in a transaction keeps its old
  snapshot, then sees the new tables; a phai-sql connection opened before sees the new schema;
  rollback: a SQLite reader's lock makes the restore Busy and leaves the file as it was.
- `refusals`: each refusal above, and the destination unchanged and usable after them.
- `encrypted_into_encrypted`: two keys, rollback and WAL; the destination opens with its own key,
  holds the source's rows, no plain text in the file.
- `power_cut_at_every_write`: rollback, WAL, and each with a 10-page cache (the transaction
  spills first): opened again, the old database or the new one, integrity_check ok.
- The whole suite: 70 test programs, 387 tests, 0 failed (`cargo test --offline --release`). No soak: wal.rs, pager.rs, write.rs and autovac.rs unchanged.
  sqllogictest not run (nothing that decides a query's result changed).

**Phai Database Studio** (the owner: "ครอบครัวเดียวกัน และ commit ด้วย"): its Restore now copies the
file beside it with `backup_to`, then calls `restore_from` on the open file (other programs may
keep it open); on Error::Unsupported it replaces the file as before. ENGINE-NEEDS.md item 2 says
"in the engine (2026-12-05)". Its own commit and HANDOFF.

### Next, in this order
1. Push when the owner says.
2. From before: count/sum/avg's 3 ms (branch fix/each-raw in D:\Project.Rust\phai-sql-fast,
   each_raw back to the old loop, Fable's first guess) measured on a quiet machine; Phai ERP on
   phai-sql in the VM Phai-Server-Test (ก8) when the VM is free.

## 2026-12-05, night: the site and README say "Rust faster than C", every outdated line fixed

The owner: "บอกไปเลย ใน github และ เว็บ บอกว่า rust เร็วกว่า c ... เอา fact ขึ้นไปด้วย" and "ตรวจดูทุกคำที่เขียนเลย
มันล้าสมัยจริงๆ". Written as the measurements say it: Phai SQL, in Rust, against SQLite, in C, and
MySQL, in C++, with the 5 December numbers beside the claim.
- **site/index.php:** the speed section headed "Rust เร็วกว่า C" / "Rust faster than C"; a new table
  (the same 100,000-row work against SQLite, WAL, 5 December), the server table replaced by 5
  December's (MySQL's RAM now below ours: shown as "6% more"), the 10-million-row tables dated 3
  December; the promise names RAM and a big insert through the server. The lead says it in one
  sentence. News: the 3 December count(*) and server cards gone; two 5 December cards (the speed,
  restore_from). Outdated lines fixed: encryption through the server works on Linux too (REMEMBER
  KEY Windows only), sqllogictest's last run dated (4 December).
- **README.md:** a "Rust เร็วกว่า C" / "Rust faster than C" section with the 5 December table, a
  badge; TLS on every system; encryption through the server on Linux; ANALYZE taken out of "not
  there yet" (it is supported), EXPLAIN named there with `Database::query_plan` as the way;
  backup_to / restore_from listed; sqllogictest dated.
- **CHANGELOG.md** (5 December), **docs/positioning.md** (the speed point brought up to date).
- Checked at http://localhost:8792 (both languages), deployed (`bash site/deploy.sh`), curl: / and
  ?lang=en 200 with the new text, the old count(*) news gone, /learn/ 200.
- Not changed: the downloads (the Windows zip and Linux tar.gz are 4 December's builds; the
  numbers were measured on main of 5 December); the family's product cards (other repositories').
- Found while looking (the owner asked): Anthropic moved the Claude Messages API from Python to
  Rust, about 70% less CPU per request (https://www.anthropic.com/research/migrating-api-to-rust).
  Not on the site.

## 2026-12-05, night: the downloads rebuilt from main 01172c6

The owner: "build ใหม่เลย" (the downloads were 4 December's; the site's numbers are 5 December's).
- **Windows:** `cargo build --release --bin phai-sql-server` at 01172c6 (Gemini's speed work and
  restore_from in), into dist/phai-sql-preview-windows with packaging/windows/อ่านก่อน.txt and
  SHA256SUMS.txt (exe 9464e128...ad88c). Zip phai-sql-0.1.0-windows-x64.zip, 2,768,744 bytes,
  SHA-256 21c5bd91...ee454.
- **Linux:** `bash packaging/linux/make.sh`: phai-sql-0.1.0-linux-x86_64.tar.gz, 2,909,110 bytes,
  SHA-256 ec20b6bc...7a79e; the program a static-pie x86-64 ELF (390d753d...35f1), installer,
  service files and the Thai readme inside, root-owned with unix modes.
- **Checked (Windows):** the new exe in a scratch folder on port 3398: password set, `mysql`
  (with --get-server-public-key) CREATE DATABASE / TABLE / INSERT / SELECT, VERSION()
  8.0.27-PhaiSQL-0.1.0; PHP mysqli (prepared and literal) and PDO with utf8mb4: Thai stored and read
  back byte for byte. (Thai typed through `mysql -e` from this console arrives as '?': the client's
  console code page, not the server.) The test server stopped by its own PID.
- **Not checked:** the Linux package in a VM (the owner's tests are using it): to run in
  Phai-Server-Test when it is free.
- Deployed (`bash site/deploy.sh`); curl: /download/server and /download/linux 200, the files'
  SHA-256 the same as built; the page shows 2026-12-05. This HANDOFF commit is local (not pushed).

## 2026-12-06: count/sum/avg's lost 1.4 ms found: `record::each_raw` back to one call site

Since Gemini's speed work (merged 2026-12-05), `SELECT count(*), sum(price), avg(price)` over
100,000 rows was slower than before it. Fable 5.2 was asked for advice only (the owner: "ฉันแค่อยาก
ได้คำแนะนำ"); its first guess: Gemini's `each_raw` fast path calls the closure `f` from two places,
so LLVM no longer inlines it into the scan's loop.

**What was done**
- src/file/record.rs: `each_raw` back to 785c4ba's loop (one call site for `f`); Gemini's
  separate fast path removed (3 lines in, 81 out). Tried first on branch fix/each-raw in
  D:\Project.Rust\phai-sql-fast (947f33d), brought onto main at the owner's word ("Bring it into
  main").

**Measured (a shared machine: the owner was working; not in facts.md)**
- `examples/bench_agg.rs` (in phai-sql-fast, not committed): the query 5 times per batch, 30 batches;
  the old code (785c4ba), main before this (badef44's code) and the fix, 8 rounds in rotating order.
- The median of each round's best batch: old 24.1 ms, main 31.2 ms, fix 24.3 ms (per query about
  4.8 / 6.2 / 4.9 ms). The fix beat main in 7 rounds of 8. Medians of all batches swung 48-73 ms
  (the busy machine), so these numbers stay here until a quiet machine measures them for facts.md.

**Tests:** the whole suite: 70 programs, 387 tests passed, 0 failed (`cargo test --offline --release`, 2026-12-06). No soak (wal.rs, pager.rs, write.rs, autovac.rs
unchanged). sqllogictest not run (record decoding is under every query's result; the owner says
when).

### Next, in this order
1. Push when the owner says.
2. On a quiet machine: bench_same_work against SQLite again, and facts.md with the count/sum/avg row.
3. From before: the Linux package and Phai ERP on phai-sql (ก8) in Phai-Server-Test when it is free.

## 2026-12-06: Phai ERP on phai-sql-server, first try on this computer (ก8): what it needs

The owner: "ลอง phai erp ใน เครื่องนี้เลย ไม่ต้อง vm ทำได้เลย clone มา". Phai ERP (PHP, MariaDB today)
cloned from its working copy D:\DesktopServer\www\phaierp (31bca1d) into a scratch folder; its
own repository not touched. phai-sql-server (main) on 127.0.0.1:3312 over a scratch folder, PHP
8.2's built-in server for the ERP, and the ERP's own `tests/e2e/run.php` (it installs through the
real web installer). Its harness takes the port from PHAI_DB_PORT in the scratch copy only (it
assumes 3306, where the owner's MySQL is).

**Fixed here (MySQL takes them; the meaning is exactly the same)**
- **DROP DATABASE** (was refused): an owner's; IF EXISTS; the tables dropped are the rows
  affected; 1008 when there is no such database; the connection that was using it is left with
  none (its transaction committed first, as MySQL commits before DDL). The files go: -wal, -shm,
  -journal, the .phdb, then -keys, and the server forgets the key it held. **Refused while another
  connection has it open** (1235, "close it first"): MySQL would drop it from under them;
  phai-sql doesn't. For that the server now counts, per file, the connections that have it open
  (src/server/inuse.rs: a `USE`, a look into another database for SHOW TABLES FROM or
  information_schema), taken before the file is looked for, so a drop and an open never cross.
  The file system refusing (another program holds it) is 1010. The ERP's installer drops its
  database when an install fails, and its tests drop and make one for every suite.
- **`int(11) unsigned`** (a display width before UNSIGNED / SIGNED / ZEROFILL) was a syntax error:
  SQLite's type names can't go on after the (n). The width goes (it means nothing; MySQL 8 drops
  it too); the range CHECK was worked out before. MariaDB's dumps write every integer so.
- **`DEFAULT current_timestamp()`** (with the parentheses, as MariaDB's dumps write it; also
  NOW(), LOCALTIMESTAMP()): now SQLite's DEFAULT CURRENT_TIMESTAMP, the same value. With a
  precision, CURRENT_TIMESTAMP(6), refused (the fraction would be lost).
- Tests: tests/server.rs `drop_database` (PHP mysqli: in use, a reader refused, dropped inside a
  transaction, DATABASE() NULL after, the files gone, 1008, IF EXISTS, made again empty);
  src/server/mysql.rs `create_table` (the two translations, and DATETIME(6) DEFAULT
  CURRENT_TIMESTAMP(6) refused).

**Still in the way, in the order the ERP meets them (285 statements of its schema and seeds;
none of these is done yet)**
1. **`SET time_zone = '+07:00'`** (dialect row 19 refuses it): the ERP sets the PHP time zone's
   offset on every connection (src/Core/Db/Db.php, Installer.php). Needs a decision: NOW() and
   friends in that offset is simple; TIMESTAMP columns kept in UTC and shown in the session's
   offset, as MySQL does, is the exact way and more work.
2. **`ON UPDATE CURRENT_TIMESTAMP`** (row 20 refuses it): 110 columns in the ERP's
   schema (`updated_at`). Proposal: a trigger per column, AFTER UPDATE, when another column changed and
   this one did not, setting it to CURRENT_TIMESTAMP. It differs from MySQL in one case: an UPDATE
   that sets the column to the value it already has (MySQL then leaves it; the trigger can't tell).
   Exact would be the server adding the column to each UPDATE's SET list.
3. **AUTO_INCREMENT on a column that isn't the whole PRIMARY KEY** (1 table, `ld_det`, inventory
   balances: the key is (site, loc, part, lot), `ld_id` AUTO_INCREMENT UNIQUE). Proposal: the
   counter as the rowid (INTEGER PRIMARY KEY AUTOINCREMENT) and the four columns a UNIQUE key,
   NOT NULL; rows without ORDER BY then come in id order, not key order as InnoDB gives them.
4. **MySQL's date and other functions missing**: YEAR, MONTH, DAY (in the seeds already),
   DATEDIFF (7 uses), DATE_FORMAT (4), DATE_ADD / DATE_SUB with INTERVAL (a syntax error now),
   LAST_DAY, GREATEST / LEAST (13). IF, IFNULL, CONCAT_WS, COALESCE, NULLIF, ROUND work. To write
   from MySQL's manual (never its code), each with a test against MySQL 8.0's answers.
- With 2 and 3 worked around in the scratch copy's schema (only there), the schema and seeds go in
  but for YEAR(). The ERP's e2e suites were not run past the installer yet: they need 1-4.

**Not changed:** sqllogictest not run (the translator's CREATE TABLE changed, not the engine's
SQL); no soak (no file code). The whole suite: 70 programs, 388 tests passed, 0 failed (`cargo test --offline --release`, 2026-12-06).

### Next, in this order
1. The owner decides rows 19 and 20 (and 3's way); then 4, the functions, written and tested.
2. Then the ERP's e2e suites, all 14, on phai-sql; then RAM against MariaDB and moving data from
   MariaDB (blueprint ก8's "done when").
3. From before: a quiet machine's numbers for facts.md; the Linux package in a VM.

## 2026-12-06, afternoon: Phai ERP on phai-sql-server, what it needed (ก8, part 2)

The owner said "Go ahead" to the proposals in the section before. Phai ERP's own e2e suites
were run on phai-sql-server again and again (a clone of D:\DesktopServer\www\phaierp in a scratch
folder; PHP 8.4, as this computer's Monrak Desktop Server runs it; the ERP's repository not
touched; its harness takes the port from PHAI_DB_PORT in the clone only), and each gap fixed here
with a test. MySQL 8.0.27 (D:\DesktopServer\mysql80, a private instance on port 3310 over a
scratch data folder; the owner's on 3306 untouched) was the referee: the same suite there passes
02-install in full; MySQL's answers for every function were taken from it.

**Done (docs/dialect.md rows 15, 19, 20, 24 changed; 36-42 new)**
- **MySQL's date functions and GREATEST / LEAST** (src/sql/mysqlfn.rs): YEAR, MONTH, DAY,
  DAYOFMONTH, HOUR, MINUTE, SECOND, DATEDIFF, DATE_FORMAT, LAST_DAY, GREATEST, LEAST, and
  DATE_ADD / DATE_SUB / ADDDATE / SUBDATE with INTERVAL (the translator makes them
  `phai_date_add(d, n, 'UNIT')`). Written from MySQL's manual; 81 answers checked one by one
  against MySQL 8.0.27 (`as_mysql_answers`): invalid dates NULL, months cut to their last day,
  two-digit years, GREATEST(5, '10') = '5'. DATE_FORMAT's week numbers and INTERVAL of two units
  are refused.
- **Time zone: one for the whole server** (`phai-sql-server --time-zone +07:00`, Config::time_zone,
  UTC by default). Each connection's thread gives 'now' in that zone (src/sql/datetime.rs
  NOW_OFFSET_MS, set per connection, zero anywhere else, so embedded use is as SQLite):
  NOW(), CURRENT_TIMESTAMP, CURDATE(), DEFAULT CURRENT_TIMESTAMP. UNIX_TIMESTAMP takes the zone
  off; UTC_TIMESTAMP / UTC_DATE / UTC_TIME added. `SET time_zone` naming the server's zone (or
  SYSTEM) is taken, another refused. **Not the proposal as written** (TIMESTAMP kept in UTC and
  shown in each session's zone): that needs every read of a TIMESTAMP column converted, index
  searches included, deep in the engine. One zone per server gives what MySQL gives inside that
  server; it differs only when a file moves to a server set to another zone, or `--time-zone`
  changes over existing data (the values don't move). The owner may want to look at this.
- **ON UPDATE CURRENT_TIMESTAMP** as proposed, the exact way: the column marked in its declared
  type (`timestamp phai_on_update`; SHOW CREATE TABLE and information_schema show it as MySQL
  does), and the server adds `col = CASE WHEN <another column changes> THEN CURRENT_TIMESTAMP
  ELSE col END` to each UPDATE's and ON DUPLICATE KEY UPDATE's SET list that doesn't set the
  column (src/server/mysql/updates.rs). The `?` are numbered first (`?1`, `?2`), so a value
  written twice takes the same parameter: the first version broke the ERP's prepared UPDATEs.
- **AUTO_INCREMENT on a column with a UNIQUE key of its own, under a PRIMARY KEY of other
  columns** (the ERP's ld_det), as proposed: the counter is the rowid, the PRIMARY KEY's columns
  a UNIQUE key, NOT NULL.
- Found on the way, each a gap the ERP met:
  - UPDATE ... JOIN ... SET as SQLite's UPDATE ... FROM; UPDATE with an alias (one table)
    written with the table's name (the engine takes no alias on UPDATE yet).
  - HAVING without GROUP BY or aggregates moved into WHERE, its aliases written out.
  - GROUP BY an alias or a position counts as grouped for ONLY_FULL_GROUP_BY.
  - SELECT ... FOR UPDATE / FOR SHARE / LOCK IN SHARE MODE: dialect row 15 said it was taken,
    but it was a syntax error. Now the server takes the write lock before the read inside a
    transaction.
  - A prepared statement's column that isn't fixed (DECIMAL as NUMERIC, an expression) with whole
    and fractional numbers: was refused; now all rows are read first and the column sent as
    NEWDECIMAL (text, as MySQL sends DECIMAL), BIGINT or DOUBLE.
  - DROP DATABASE waits up to 10 s for another connection to let go (one just closed may not
    have been seen yet) before refusing.
- Tests: src/sql/mysqlfn.rs (3), src/server/mysql/updates.rs (5: ON UPDATE added, UPDATE JOIN,
  one table with an alias, HAVING, locking reads), mysql.rs `create_table` and `functions` (more
  cases), tests/server.rs `phai_erp_forms` (PHP mysqli, prepared statements, a server at +07:00:
  time zone, ON UPDATE, JOIN, alias, HAVING, GROUP BY alias, FOR UPDATE, dates, DECIMAL).
  Before them, a live comparison of ON UPDATE and UPDATE ... JOIN against MySQL 8.0.27: the same
  rows and the same moved timestamps.
- The whole suite: 70 programs, 397 tests passed, 0 failed. No soak (wal.rs, pager.rs, write.rs,
  autovac.rs unchanged). sqllogictest not run: src/sql/func.rs (new function names) and
  datetime.rs ('now' plus an offset that is zero outside the server) changed; the owner says when.

**Where Phai ERP stands on phai-sql (its suites, PHP 8.4)**
- 02-install 39/39, 03-master 78/78, 04-inventory 98/98: all pass. The ERP's whole schema and seed
  data (285 statements) go in unchanged.
- 05-purchase 95 + 4 failing, 06-sales 96 + 1, 07-production 68 + 13, 08-accounting 177 + 5,
  09-ai 35 + 1: these fail without an error in the log (an answer that differs), still to find
  one by one. Known differences that may be among the causes: ON DUPLICATE KEY UPDATE's affected
  rows (MySQL 0 unchanged / 2 updated; phai-sql 1); DECIMAL as REAL (row 25, the owner's
  decision still open).
- 10-15 not reached: the demo data stops at **'2026-12-06' into a DATETIME column**: MySQL takes a
  date alone and stores it at 00:00:00; phai-sql refuses it (row 3's CHECK). Next to fix.

### Next, in this order
1. Phai Database Studio: import and convert SQL (the owner, 2026-12-06: "ใน phai database studio
   น่าจะมี ตัว import และ convert sql นะ เสร็จงานนี้ แล้วไปทำต่อเลย").
2. Phai ERP: a date into DATETIME; then the failing checks of 05-09, then 10-15; then RAM against
   MySQL and moving data from MySQL (ก8's "done when").
3. Push when the owner says. sqllogictest when the owner says.

## 2026-12-06, evening: a MySQL / MariaDB script into phai-sql (import and convert)

The owner: "ใน phai database studio น่าจะมี ตัว import และ convert sql นะ เสร็จงานนี้ แล้วไปทำต่อเลย".
The engine side is here, so Phai Database Studio, phai-sql-server and Phai Suite all share it.

**What was done**
- **`phai_sql::server::import_mysql(db, script, time_zone)`** (src/server/import.rs): a script
  from mysqldump, phpMyAdmin or a hand-written .sql, statement by statement, as phai-sql-server
  takes it from a client:
  - the same translation (mysql.rs), ALTER TABLE plans (alter.rs) and ON UPDATE columns;
  - DELIMITER lines as the mysql client reads them;
  - left out, with a note: CREATE / DROP DATABASE and USE (the file is the database), SET NAMES and
    the like, LOCK TABLES, the script's own transactions, DISABLE / ENABLE KEYS;
  - stored procedures, functions and events refused.
  - All of it is one transaction, with foreign keys off while it runs (as mysqldump's own `SET
    FOREIGN_KEY_CHECKS = 0`), then PRAGMA foreign_key_check counted. An error stops it with the
    statement's number and first words, and leaves the database as it was.
  - TIMESTAMPs: mysqldump writes them in UTC (`SET TIME_ZONE='+00:00'`). The TIMESTAMP columns of
    the tables the script made are moved into `time_zone`, the zone the file will be served in
    (dialect row 19). Rows with TIMESTAMPs in another zone, put into a table that was there
    before, are refused.
- **`phai_sql::server::convert_mysql(script, time_zone)`**: the same over a database in memory,
  giving the statements phai-sql ran (the script in SQLite's SQL); the result makes the same
  database on its own (tested).
- **`phai-sql-server <folder> --import <database> <dump.sql> [--time-zone +07:00]`**: into the
  folder's database, made in WAL mode when it isn't there (and removed again if the import
  fails). This is the "move data from MariaDB" of blueprint ก8.
- Gaps found on a real mysqldump, fixed:
  - **`AUTO_INCREMENT=n` as a table option** was refused for a new table. Now the counter starts
    there (sqlite_sequence's seq = n - 1, as SQLite keeps it).
  - **Index names.** MySQL's belong to their table; SQLite's share one name space with every
    table and index. A foreign key's index, named for its column, often names another table
    (`KEY fa_category` in fa_mstr beside the table fa_category), and two tables often have keys of
    the same name. A MySQL key's index is now `table.name` in the file (an unnamed key
    `table.<first column>`, as MySQL names it). SHOW CREATE TABLE, SHOW INDEX and
    information_schema show `name`, and ALTER TABLE ... DROP INDEX finds either form (older files'
    plain names still work).
- **Checked on real data:** Phai ERP's schema and seed data loaded into MySQL 8.0.27 (a private
  instance), dumped by MySQL's own mysqldump (1,036,898 bytes, --triggers), then
  `phai-sql-server --import` at +07:00:
  - 279 statements, 125 tables, 2.4 s;
  - every table's row count the same as MySQL's (8,957 rows), integrity_check ok.
- Tests: src/server/import.rs (3):
  - a mysqldump-shaped script: header, a child table put in before its parent, LOCK TABLES,
    DISABLE KEYS, phpMyAdmin's ALTER TABLE key, a DELIMITER trigger, TIMESTAMPs moved from UTC;
  - nothing changes when a statement fails, and procedures are refused;
  - a converted script makes the same database.
  mysql.rs's create_table expectations now carry `table.name` indexes.
- The whole suite: 70 programs, 400 tests passed, 0 failed (`cargo test --offline --release`, 2026-12-06). No soak (no file code). sqllogictest not run.

**Not done yet**
- Encrypted target files through `--import` (opened plain only). Phai Database Studio's import
  opens with the file's key.
- A dump not in UTF-8 is refused with a clear word; mysqldump writes utf8mb4 by default.
- Procedures, functions, events: refused (phai-sql has none).

### Next, in this order
1. Phai ERP on phai-sql: a date alone into DATETIME (the demo data stops there); the checks of
   05-09 that fail without an error; then 10-15.
2. Push when the owner says. sqllogictest when the owner says.

## 2026-12-06, night: dates as MySQL stores them, SET left to right (stopped midway; committed in the next section)

The owner: "ทำตามที่เสนอเลย ERP ก่อน แล้วค่อย tunnel", then mid-way "พอก่อน เขียนไว้ใน handoff".
**Nothing here is committed**: the changes are in the working tree, the whole suite was not run.

**What was done (in the working tree)**
- **A value into DATE / DATETIME / TIMESTAMP is stored as MySQL stores it** (dialect row 3):
  - `mysqlfn::store(v, fsp)` and the SQL function `phai_store_date(v, fsp)` (src/sql/mysqlfn.rs):
    '2026-12-06' into DATETIME is '2026-12-06 00:00:00'; '2026/12/6', '20261206', 20261206,
    '2026-12-06T10:05', '2026-12-06 9:5:3' in MySQL's one form; a fraction rounded to the column's
    digits (carrying into the next second, day, year: '2026-12-31 23:59:59.9' is '2027-01-01
    00:00:00'); a time dropped for a DATE (MySQL's Note 1292). Not a date: left as it is, for the
    column's CHECK to refuse with 1292, as before.
  - src/server/mysql/dates.rs `store_dates`: INSERT / REPLACE VALUES rows (with or without a column
    list), INSERT ... SET, ON DUPLICATE KEY UPDATE and UPDATE SET lists. A literal is written out
    again in MySQL's form (the SQL stays plain SQLite); a `?` or an expression is wrapped in
    `phai_store_date(..., fsp)`. INSERT ... SELECT is left to the CHECK (refused, not different).
  - Every case checked against MySQL 8.0.27 (the private one on 3310) before being written down.
- **SET lists left to right**: MySQL evaluates a single-table UPDATE's SET list, and ON DUPLICATE KEY
  UPDATE's, left to right (`SET a = a + 1, b = a` gives b the new a); SQLite reads the old row.
  This was a silent difference, and it is why the ERP's PO, sales order and (likely) vouchers did not
  close: `UPDATE pod_det SET pod_qty_rcvd = pod_qty_rcvd + ?, pod_status = IF(pod_qty_rcvd >=
  pod_qty_ord, 'C', 'O')`. mysql/updates.rs `left_to_right` writes a column set earlier as its
  expression (`?` numbered first; number_params is now done once). A name inside a subquery is the
  subquery's own and `VALUES(a)` the inserted row, as MySQL; an UPDATE of several tables is left as
  it is (MySQL promises no order). Checked on MySQL: `UPDATE w SET a = a + 1, b = a * 10, a = a +
  100, c = (SELECT a FROM (SELECT 7 AS a) x) + a` gives 102, 20, 109 there and here.
  Still to write in docs/dialect.md: rows 3 (dates stored) and 43 (left to right, and its one limit:
  an unqualified name in a subquery that has no such column means the row's old value here).
- Both run in session.rs `prepare_tokens` and import.rs, before ON UPDATE CURRENT_TIMESTAMP.
- Tests: mysqlfn `stored_as_mysql_stores`; dates.rs (3); updates.rs `set_left_to_right`;
  tests/server.rs `phai_erp_forms` gains a `stored` line (PHP mysqli, literal, prepared, UPDATE, a
  bad date's 1292) equal to MySQL's own output of the same script. These pass (lib: dates, updates,
  mysql, mysqlfn; server: phai_erp_forms). **The whole suite was not run; no soak needed (no file
  code); sqllogictest not run.**

**Phai ERP's suites with the date fix only** (before left_to_right; run in the scratch folder,
PHP 8.4's own web server on 8791, phai-sql-server on 3312 at +07:00):
- 02 39/39, 03 78/78, 04 98/98, 12-petty-cash 39/39, 13-signatures 36/36: pass.
- **10-15 are reached now** (the date stopped them before).
- Failing, with what is known:
  - 05 (4) and 06 (1): PO / order not closed: the left-to-right SET above (fixed, not re-run).
  - 08 (5) voucher paid, partial payment, fully paid, cancel receipt; 11-demo (1) two rates: likely
    the same; re-run to see.
  - 07: "WO firm with components from BOM": RM2 5 instead of 5.5, the BOM line's ps_scrap
    (decimal(5,2), 10 from the PUT /api/boms/SUB) read back as 0. Not found yet: run_keep.php (a
    copy of run.php that keeps the database) was started to look into it, then stopped.
  - 07 "people list": `GET /api/people?q=สม` failed as an HTTP request: probably PHP's web server
    and a raw Thai URL, not phai-sql; check on Apache.
  - 09 "sidebar has no chat while AI is off": not looked at.
  - 10 ".htaccess served": PHP's web server ignores .htaccess; Apache's job, not phai-sql's.
  - 14: `UPDATE ... WHERE ... LIMIT 1` refused (1064 near LIMIT). To do: UPDATE / DELETE with ORDER
    BY / LIMIT as `... WHERE rowid IN (SELECT rowid FROM t WHERE ... ORDER BY ... LIMIT n)`.
- The scratch ERP: %TEMP%\claude\s\719775562593\scratchpad\erp (phaierp, data, router.php); the
  e2e command: `PHAI_URL=http://127.0.0.1:8791 PHAI_DB_PORT=3312 PHAI_DB_USER=admin
  PHAI_DB_PASS=erp-test-1 php tests/e2e/run.php [suite]`. Servers and the MySQL on 3310 are stopped.

### Next, in this order
1. Run the whole suite; if it passes, dialect.md rows 3 and 43, then commit.
2. Phai ERP: re-run 05-15; then ps_scrap (07), UPDATE ... LIMIT (14), 09's sidebar.
3. Phai Database Studio: the PHP tunnel, then SSH (ask before downloading russh) (the owner,
   2026-12-06: "ERP ก่อน แล้วค่อย tunnel").
4. Push when the owner says. sqllogictest when the owner says.

## 2026-12-06, night (2): SET left to right through subqueries; dates and SET order committed

The owner: "อ่าน handoff แล้วทำต่อ". The section before this one left its work uncommitted; it is
committed now, with what checking it found.

**A name inside a subquery, as MySQL finds it** (mysql/updates.rs `left_to_right`, `scope`)
- The night's work left one limit (dialect row 43): an unqualified name inside a subquery whose
  tables have no such column was read as the row's old value here. Asked of MySQL 8.0.27 (a
  private instance on 3310 over a fresh scratch data folder): it reads the row's **new** value
  there (`UPDATE w SET a = a + 10, b = (SELECT a FROM o ...)` gives b 11), through two levels of
  subquery, a derived table without the column, and the second part of a UNION. A silent
  difference, so it is closed, not written down as a limit.
- Each such name is looked up as MySQL does, from the innermost SELECT outwards: its FROM's tables
  (columns from the database: `left_to_right` now takes `cols`, the callers in session.rs and
  import.rs pass `db.table`), derived tables (their select list's names), JOIN ... USING, the
  select list's aliases after the select list; the row's when none has it. `t.a` is the row's
  unless a subquery's own table goes by `t`.
- **Refused** (`Error::Unsupported`) when the subquery reads something whose columns can't be known
  here (a view, a CTE, a table function, `*` from a derived table) and the name is a column set
  earlier: who owns it can't be told, so it is not guessed.
- What it must bear: the parentheses are matched once per expression and each subquery read once
  however many names in it are looked up (3,000 subqueries in one SET list: one test, well under
  its 5 s bound); a list that doubles at each step (`SET a = a + a, a = a + a, ...`) would grow
  without end, so past 100,000 written tokens it is refused.
- Tests: updates.rs `set_left_to_right_in_subqueries` (each case's answer from MySQL), and
  tests/server.rs `phai_erp_forms` gains an `ltr` line (a prepared UPDATE like the ERP's pod_det,
  subqueries, a UNION, ON DUPLICATE KEY UPDATE with VALUES()), equal to MySQL's own output of the
  same PHP lines (`ltr 11 1 16|2 42 2|7 7 0`).
- docs/dialect.md: row 3 (dates stored as MySQL stores them; INSERT ... SELECT still left to the
  CHECK) and row 43 (new) written.

**The whole suite passes** (70 programs, 406 tests; tests/server.rs's `phai_erp_forms` ran with PHP 8.2).
No soak needed (no file code changed). **sqllogictest not run** (the SET rewrite and the dates decide
results only for statements through the server, but the rule says to say it).

### Next, in this order
1. Phai ERP: re-run 05-15 on phai-sql-server; then ps_scrap (07), UPDATE / DELETE ... ORDER BY /
   LIMIT (14), 09's sidebar.
2. Phai Database Studio: the PHP tunnel, then SSH (ask before downloading russh) (the owner,
   2026-12-06: "ERP ก่อน แล้วค่อย tunnel").
3. Push when the owner says. sqllogictest when the owner says.

## 2026-12-06, late night: Phai ERP 05-15 again; UPDATE / DELETE ... LIMIT; each database's own time zone; DECIMAL as MySQL sends it

The owner: "Go on with ERP", and mid-way: "ตอนสร้าง database set database เป็น time default ของระบบเลย".

**Phai ERP's suites** (scratch ERP as before: PHP 8.4's web server on 8791, phai-sql-server on 3312,
now started **without** `--time-zone`: it took this computer's +07:00 itself). Before today's fixes,
after the dates / SET-order commit: 02 39, 03 78, 04 98, **06 97 (all pass now)**, 12 39, 13 36 pass;
05 1 left, 07 2, 08 3 (from 5), 09 1, 10 1, 11 1, 14 stopped at `UPDATE ... LIMIT 1`.
After today's fixes (last full run, e2e-all6, with the whole cargo suite building beside it):
02 39, 03 78, 04 98, 06 97, 11 12, 12 39, 13 36, **14 64**, 15 1 pass; run alone just before, **05 99
and 08 182 pass too**. What still fails is not phai-sql's:
- 05 "no browser ... print page" and 08 "e-Tax sent ... PDF/A-3": the PDF made by a headless browser,
  slow under load (both pass when the suite runs alone).
- 07 "people list": `GET /api/people?q=สม`, a raw Thai URL that PHP's own web server refuses.
- 09 "sidebar has no chat while AI is off": served at `/`, the test's E2E_BASE is empty and its
  `/ai"` matches the page's `/settings/ai"` link (checked); under Apache at /phaierp it is distinct.
- 10 ".htaccess served": PHP's web server ignores .htaccess.
- The scratch ERP's tests/e2e/run_keep.php (run.php that keeps the database, to look into a failure)
  is mine; the debugging lines put into Bom.php and Db.php were taken out again.

**UPDATE / DELETE ... ORDER BY / LIMIT n of one table** (src/server/mysql/limits.rs, dialect row 44)
- Written as `... WHERE rowid IN (SELECT rowid FROM t WHERE w ORDER BY o LIMIT n)`: the same rows.
  Without ORDER BY, the primary key's order (InnoDB's for a scan; MySQL's manual promises none), else
  the first UNIQUE key of NOT NULL columns, else the order rows came. ORDER BY without LIMIT goes when
  the order can't show. An alias is written as the table's name.
- Refused where the order rows are changed in would show (here they change in rowid order): ORDER BY
  on a table with triggers; UPDATE ... ORDER BY setting a PRIMARY KEY / UNIQUE column (`SET pos = pos +
  1 ORDER BY pos DESC`); a WITHOUT ROWID table; columns named rowid, _rowid_ and oid all. `LIMIT a, b`,
  OFFSET, LIMIT before ORDER BY: 1064, as MySQL. A count past i64 is every row.
- Runs last in session.rs `prepare_tokens` and in import.rs.
- Tests: limits.rs `rows_picked_as_mysql_picks_them`; tests/server.rs `phai_erp_forms` gains a `limit`
  line equal to MySQL 8.0.27's output of the same PHP (`limit 1 b 10|3 b 30|4 a 5 1064`). ERP 14: 64 ok.

**Each database keeps its own time zone** (the owner's word above; dialect row 19)
- `CREATE DATABASE`, `PHAI CREATE DATABASE ... ENCRYPTED` and `--import` into a new database give it the
  server's zone, kept in the file: Phai's own table `_phai_settings (name, value)`, row
  `time_zone = '+07:00'` (server/mod.rs `database_time_zone`, `set_database_time_zone`, SETTINGS_TABLE).
- The server's zone is now **the computer's** unless `--time-zone` says another
  (`system_time_zone()`, the offset of the day it starts; the start line says "new databases kept in
  +07:00"). `Config::new` keeps UTC for programs that embed the server.
- A connection works in its database's zone (`Session::zone`, set on USE; the server's for a file
  without one, information_schema and mysql). The file carries its zone to another server. `SET
  time_zone` may name that zone (or SYSTEM); a connection that named a zone and then USEs a database
  kept in another is refused (1235), not silently moved.
- `_phai_settings` is hidden from MySQL's clients: SHOW TABLES, information_schema, mysqldump, DROP
  DATABASE's count, the import report (`is_internal_table`); a statement naming it gets 1146. Any
  SQLite program reads it. Phai Database Studio (another repository) shows it today; it may want to
  hide it too.
- Why not the header: application_id already holds `PHAI` (header.rs PHAI_APPLICATION_ID) and
  user_version belongs to programs.
- One risk, said once: a zone with summer time keeps the offset of the day the database was made.
- Tests: tests/server.rs `each_database_keeps_its_time_zone` (made at +07:00, served at +07:00 by a
  server set to UTC; an older file in the server's zone; the refused USE; the hidden table) and
  `database_time_zone_in_the_file`.

**DECIMAL(p,s) sent as MySQL sends it** (dialect row 25, the sending part) — what ERP 07's "RM2 5
instead of 5.5" really was
- The value was stored right (5.5). The text protocol took each column's type from the **first row**:
  `wod_qty_req decimal(15,5)` with 30 first was announced LONGLONG, and PHP with native types
  (PDO's STRINGIFY_FETCHES off, as the ERP sets it) turned "5.5" into int 5. Silent, and in money columns.
- Now a column whose origin is a declared DECIMAL(p,s) (origin.rs `decimal_of`; DECIMAL alone is
  (10,0); SQLite's bare NUMERIC is not one) is announced as DECIMAL with s decimals in both protocols,
  and every value sent with s digits, rounded half away from zero from its shortest digits
  (proto.rs `decimal_text`): `30.00000`, `0.125` in (5,2) is `0.13`, never `-0.00`, as MySQL sends
  what it stored. Checked against MySQL 8.0.27 through PHP mysqli (text and prepared).
- tests/server.rs `phai_erp_forms`: three older expectations (`join A1 100`, `alias B1 150`,
  `decimal 10|10.5`) were phai-sql's own output, not MySQL's: MySQL gives `100.00`, `150.00`,
  `10.00|10.50` (checked); corrected. A new `decimal` line from MySQL's own output.
- **Still open, the same kind of gap: expression columns in the text protocol** (`IF(x, 1, 2.5)`,
  `SUM(decimal)`, `a * 1.5` without a fixed affinity) still take their type from the first row, so a
  PHP client with native types can get 2 for 2.5. The binary protocol already reads all rows first.
  For the text protocol that would hold a whole result in memory; the choice (buffer up to a bound,
  or announce such columns as DECIMAL text) is the next item.

**Numbers in CONCAT, CONCAT_WS, GROUP_CONCAT as MySQL writes them** (dialect row 45) — ERP 05, 08, 11
- `CONCAT` became SQLite's `||`, which writes a REAL 7.0 as `7.0` (MySQL: `7`) and a DECIMAL(10,2) of
  200 as `200` (MySQL: `200.00`). Now each argument goes through `as_text` (mysql.rs): strings and
  whole numbers as they are, a decimal literal as written (`2.50`), the rest through `phai_text(x)`
  (mysqlfn.rs: a REAL as MySQL writes a DOUBLE, `double_text`, the same as the protocol's). A
  DECIMAL(p,s) column named alone as an argument is put in `phai_decimal(col, s)` before translation
  (mysql/decimals.rs `concat_decimals`, the scale from the tables the statement names,
  `decimal_scale`; session.rs and import.rs).
- `CONCAT_WS` the same (SQLite's concat_ws skips NULLs as MySQL does).
- `GROUP_CONCAT`: its expressions the same; `GROUP_CONCAT(a, b)` is MySQL's a and b joined (SQLite
  would take b as the separator); **`SEPARATOR` now before `ORDER BY`**: written after it (as
  before today), SQLite read the separator as a second ORDER BY term and used `,`, silently.
- SHOW CREATE VIEW takes `phai_text` / `phai_decimal` off again (showcreate.rs), so mysqldump writes
  the view as it was given.
- Tests: mysql.rs `functions`, decimals.rs `decimal_columns_in_text`, showcreate.rs, and a `concat`
  line in `phai_erp_forms` equal to MySQL 8.0.27's output (a view included).
- Still open (said in row 45): an expression of DECIMALs (`amt * 2`, `ROUND(amt, 2)`, `SUM(amt)`)
  has a DECIMAL type with a scale in MySQL; here it is written as a number.

**The whole suite passes** (70 programs, 412 tests, with all of the above). No soak needed (no file
code changed). **sqllogictest not run** (translation and the protocol changed, the engine's SQL didn't).

### Next, in this order
1. MySQL's DECIMAL through expressions: the types of expression columns in the text protocol, and
   the scale of `amt * 2`, `ROUND(amt, 2)`, `SUM(amt)` (both above). One piece of work: give the
   translator the columns' DECIMAL scales and work the result's type out as MySQL's rules do.
2. Phai ERP: what still fails (listed above), then the whole run on Apache (07's Thai URL, 10's
   .htaccess are the PHP web server's, not phai-sql's).
3. Phai Database Studio: the PHP tunnel, then SSH (ask before downloading russh).
4. Push when the owner says. sqllogictest when the owner says.


## 2026-12-07: MySQL's DECIMAL through expressions, DECIMAL values stored as MySQL stores them, CAST / TRUNCATE / MOD

The owner: "Yes, go on" (item 1 of the list above), then "ทำต่อๆ เลยให้จบๆ". Each rule below was
checked against MySQL 8.0.27 (D:\DesktopServer\mysql80, a private instance on port 3310) through
PHP mysqli with native types, text and prepared; the scratch probes compared 76 expressions, 21
stores, 20 CAST / TRUNCATE calls line by line.

**The type of each result column, as MySQL works it out** (new src/server/mysql/types.rs; dialect 25)
- Worked out from MySQL's tokens before translation (after it, `2.50` and `2.5` are one REAL and
  `a / b` reads `a * 1.0 / b`): a small reader of expressions by MySQL's precedence, the FROM's
  tables (aliases, joins, derived tables as unknown), correlated subqueries.
- Rules: columns by declared type; `2.50` DECIMAL(3,2), `1e2` DOUBLE; `+ -` larger scale, `*` scales
  added, `/` dividend's + 4, `%` larger; ROUND / TRUNCATE(x, n) min(n, s); CEIL / FLOOR of a DECIMAL
  an integer; SUM s (an integer's SUM is DECIMAL(p+22,0), as MySQL's), AVG s + 4; IF / IFNULL /
  COALESCE / CASE / GREATEST / LEAST joined; CAST; comparisons an integer; precision 65, scale 30.
- session.rs: `result_types` before translation, kept for the statement (`Session::types`, and
  `Prepared::result`), applied by `typed` over with_origins in every path (text, binary,
  prepare's column definitions). A column so typed is one type in every row, so the binary
  protocol no longer reads a whole result first for it.
- What it can't tell (a date, a variable, `?`, a function not listed, a view's column, a UNION) keeps
  the old way for that column only. Plain columns cost nothing (it returns at once).
- proto.rs: a whole REAL in an integer column goes as the integer; text a DECIMAL expression gives
  goes as it is.
- Bounds: depth 600 (parentheses, unary signs, NOT, subqueries; deeper is "not known", never a
  stack overflow), each token read a fixed number of times (5000 columns in well under 5 s).
- Still different (dialect 25): IF / CASE whose branches have different scales: MySQL writes each
  row in its branch's form (`IF(c, 1, 2.5)` gives `1`), here in the column's scale (`1.0`). Some
  integer columns' display length (21, MySQL 11).

**DECIMAL values stored as MySQL stores them** (mysql/dates.rs, now `store_values`; mysqlfn.rs
`store_decimal`, `phai_store_decimal`; dialect 25)
- Why: 0.125 went into DECIMAL(10,2) as 0.125; MySQL keeps 0.13, so every sum and product after it
  differed (`amt * 2` 0.25 against 0.26; AVG 100.062500 against 100.065000).
- The date pass grew a kind for DECIMAL(p,s) (`Store::Dec`): a literal written already rounded
  (`0.125` is `0.13`, `1.005e0` `1.01`, `0.5` in DECIMAL(4,0) `1`); anything else wrapped in
  `phai_store_decimal(x, p, s, 'col', ignore)`. Past p - s digits after rounding: 1264; a text that
  isn't a number: 1366 (session.rs maps both); INSERT IGNORE / UPDATE IGNORE: the column's end, a
  text's leading number, as MySQL's warnings leave them.
- Where: VALUES rows, INSERT ... SET, UPDATE's SET, ON DUPLICATE KEY UPDATE, and now INSERT ...
  SELECT's list by place (dates too: before, a date from a SELECT was left to the CHECK). Not past
  `*` or a UNION (said in dialect 25).

**CAST, TRUNCATE, MOD as MySQL's** (dialect 4, 46)
- `CAST(x AS SIGNED / UNSIGNED)` did nothing (SIGNED is no type in SQLite: 2.5 stayed 2.5). Now
  `phai_signed(x, how, unsigned)`: MySQL rounds a DECIMAL half away from zero (2.5 is 3) but a
  DOUBLE half to even (2.5e0 is 2) and reads a text's leading integer ('2.5' is 2), so x's type is
  needed: types.rs `signed_casts` gives it from the tables (session.rs and import.rs); the translator
  knows literals; not known and ending in .5: refused. A negative AS UNSIGNED: refused.
- `CAST(x AS DECIMAL(p,s))`: `phai_store_decimal(x, p, s, '', 1)`. `CAST(amt AS CHAR)` writes the
  column's scale (decimals.rs).
- `TRUNCATE(x, n)` didn't exist: now mysqlfn.rs's `truncate`.
- `%` and MOD: SQLite's `%` makes both sides integers (0.13 % 7 was 0): now `phai_mod`.
- `a * b DIV c` was translated as `a * (b DIV c)`: the left side of DIV and `%` now runs back over
  the operators of its level (`term_start`), and `operand_start` no longer takes a keyword before a
  group for a function (`SELECT (a) % 24` read as a call `SELECT(...)`).
- SHOW CREATE VIEW writes `CAST(... AS SIGNED)`, `CAST(... AS DECIMAL(p,s))` and `MOD(...)` back.

**Tests**: types.rs (MySQL's types for 70 expressions, scopes, large and odd input, signed_casts);
mysqlfn.rs (stores, CAST, TRUNCATE, MOD: MySQL's answers); dates.rs `decimals`; decimals.rs;
showcreate.rs; mysql.rs translation; tests/server.rs `phai_erp_forms` gains an `expr` line equal to
MySQL 8.0.27's output of the same PHP (text and prepared, sums, 1264, 1366, IGNORE, UPDATE).

**The whole suite passes** (70 programs, 419 tests). `the_mysql_command`'s `7 / 2` is now `3.5000`, MySQL's own client's answer (it held phai-sql's old `3.5`). No soak needed (no file code changed). **sqllogictest not run** (translation and the server changed; the engine's own SQL didn't, but MySQL functions were added to mysqlfn.rs).

**Phai ERP on this commit** (the owner: "Yes, run ERP"). PHP 8.4's web server, 02-15: all pass
but 07 (Thai URL), 09 (the ERP at `/`), 10 (`.htaccess` served), the web server's, as before; 05 and
08 now pass in the full run. **On Apache**: a second instance of D:\DesktopServer\apache24 from a
copy of its config (port 8792, the ERP at /phaierp, php84's folder on PATH so curl loads; the
machine's own Apache on 80/443 untouched): **all 14 suites pass** (781 checks, 601 s).

### Next, in this order
1. Phai Database Studio: the PHP tunnel, then SSH (ask before downloading russh).
2. The owner's word on dialect 25's last question: DECIMAL past 15 digits (say so, or refuse p > 15).
3. Push when the owner says. sqllogictest when the owner says.

## 2026-12-07, night: Phai Database Studio's PHP tunnel (item 1 of the list, its first half)

The owner: "ทำต่อเลยๆ". The work is in two other repositories, as the proposal of 2026-12-06 said
(the shared part in the shared layer): **phai-data's `tunnel`** (Phai Studio, its HANDOFF's section of
this night: one PHP file on a web host, every request and answer encrypted and signed with the file's
key, HTTPS; transactions kept and sent whole, their reads checked again at the end) and **Phai
Database Studio's Add Connection** (its HANDOFF: Through the web (PHP tunnel), Make the file...).
Nothing in this repository changed but this section.

What it showed of phai-sql-server: PHP's mysqli (7.4, 8.2, 8.4) through the tunnel does everything
the test asks of it (multi_query, prepared statements with NULL, 1.3 MB values, BEGIN / ROLLBACK /
COMMIT); TEXT refuses 1.3 MB as MySQL does (1406; MEDIUMTEXT takes it); PHP 5.6's mysqli cannot log
in, since the server offers caching_sha2_password only, as MySQL 8 does by default (MySQL 8 turns
5.6 away earlier still, on its charset 255). A mysql_native_password account would let PHP 5.6 in:
not done, not asked for.

### Next, in this order
1. Phai Database Studio: the SSH tunnel (ask before downloading russh).
2. The owner's word on dialect 25's last question: DECIMAL past 15 digits (say so, or refuse p > 15).
3. Push when the owner says. sqllogictest when the owner says.

## 2026-12-07, night: Phai Database Studio through SSH (item 1 of the list, its second half)

The owner, asked whether to download russh: "ลองไปหาดูใน phai-os", then "งั้นก็ทำเลย". phai-os had
an SSH server of its own (crates/phai-ssh, from the RFCs on phai-crypto); its **client side** was
written there (phai-os 15e8344 and the commit after it; its server/HANDOFF.md says what and how it
was tried against OpenSSH 10.3: every host key and cipher, 4 MB through 65 key renewals). Nothing
was downloaded. Then **phai-data's `net`** (Phai Studio): every driver opens its socket through it,
straight or through SSH. And **Phai Database Studio's Add Connection** gains an SSH tab, the server's
key asked about the first time and remembered (its HANDOFF). Nothing in this repository changed but
this section.

What it showed of phai-sql-server: reached through SSH it answers as straight (MySQL through the
tunnel in 330-730 ms in a debug build, 520 KB of Thai text there and back). One gap: **CREATE
DATABASE / DROP DATABASE as a prepared statement** are refused ("(1235) phai-sql doesn't support
this yet: CREATE DATABASE here (the server handles it)"): the text protocol takes them
(src/server/session.rs, `"CREATE" | "DROP" if w1 == "DATABASE"`, only when `binary.is_none()`), the
prepared one falls through to the translator. MySQL 8 takes both prepared. phai-data's
Connection::execute prepares even without parameters, which is how it was found.

### Next, in this order
1. phai-sql-server: CREATE / DROP DATABASE (and SCHEMA) as prepared statements, as MySQL takes
   them, with a test through phai-data's execute and PHP's PDO.
2. The owner's word on dialect 25's last question: DECIMAL past 15 digits (say so, or refuse p > 15).
3. Push when the owner says (phai-sql, phai-studio, phai-dbstudio, phai-os). sqllogictest when the
   owner says.

## 2026-12-07, night: CREATE / DROP DATABASE as prepared statements (item 1 of the list)

The owner: "Start it". phai-sql-server refused CREATE DATABASE / DROP DATABASE (and SCHEMA) sent
as a prepared statement ((1235) "... CREATE DATABASE here (the server handles it)"): the text
protocol runs them in `Session::database` (src/server/session.rs), the prepared one fell through to
the translator. MySQL 8 prepares both. Found through Phai Database Studio over SSH, since
phai-data's `Connection::execute` prepares every statement.

- **What changed:**
  - **PREPARE:** a new `PrepKind::Database(tokens)` keeps the statement. Its answer has no columns
    and no parameters.
  - **EXECUTE:** runs those tokens through the same `Session::database` as the text protocol, so
    it gives the same answers: an owner's only (1044), IF [NOT] EXISTS, rows affected, 1007 / 1008,
    the drop refused while another connection uses it (1235), and the dropper left with no
    database.
  - **At every execute:** everything is checked again. A statement run twice finds the database
    already made (1007) or already gone (1008).
  - **A `?` for the name:** refused at prepare with 1064, as MySQL refuses it (a database's name is
    not a value).
- **Tests:**
  - **tests/server.rs `databases_as_prepared_statements`**, through PHP 8.2:
    - mysqli: create, run again, IF NOT EXISTS, a Thai name with SCHEMA, `?` refused, a reader
      refused, the drop refused while in use then done (2 tables), no database left, the files
      gone, drop again, IF EXISTS;
    - PDO with emulation off: create, drop, drop again.
  - **phai-data (Phai Studio) `databases_made_and_dropped_through_execute`:** the same through
    `Connection::execute`, against phai-sql-server in its process.
  - `drop_database` (the text protocol's) passes unchanged.
- sqllogictest was not run (the owner's word): the change is in the server's session, not in what
  decides a query's result.

### Next, in this order
1. The owner's word on dialect 25's last question: DECIMAL past 15 digits (say so, or refuse p > 15).
2. Push when the owner says (phai-sql, phai-studio, phai-dbstudio, phai-os). sqllogictest when the
   owner says.

## 2026-12-07, night: DECIMAL past 15 digits, refused as a value (dialect 25's last question)

The owner, on the proposal "refuse the value, not the column": "Yes, do it". A DECIMAL column of any
size is made (DECIMAL(18,2), (20,4) are common in schemas and dumps). A value that the file keeps
exactly goes in and comes back with the same digits. A value it can't keep exactly is refused with
1235 and never stored changed: "phai-sql doesn't support this yet: 12345678901234567.89 for column
'big': a DECIMAL is kept as SQLite's REAL here, exact to about 15 significant digits...". A CAST
names `CAST(... AS DECIMAL(p,s))`.

- **Where:** `store_decimal` (src/sql/mysqlfn.rs) answers with a `DecErr` (Range 1264, NotNumber 1366,
  Inexact). After rounding to the scale, the value has to read back as the same digits the server
  will send (`decimal_text`).
  - A whole number in BIGINT's range is kept as an integer, exact to its last digit.
  - A text is read as written (`number_span`, `plain_digits`), not through a REAL first:
    `'12345678901234567.89'` is not 12345678901234568.
  - A REAL worked out by an expression, or a client's DOUBLE, is refused past 15 significant
    digits. Its digits there are binary noise where MySQL's exact arithmetic has others:
    `0.1 + 0.2` in DECIMAL(30,20) is refused; in DECIMAL(30,15) it is 0.300000000000000.
- **Two gaps found on the way, fixed in the same change:**
  - **Literals:** a number literal in INSERT / UPDATE went through a REAL at translate time, and was
    written back as `12345678901234567.00`, which the engine read as a REAL (the last digit lost).
    Now its digits go as written, and a whole number as an integer (src/server/mysql/dates.rs).
  - **Infinity:** the text `'1e999999999'` was stored as infinity. Now it gets 1264, or the column's
    end under IGNORE.
  - An exponent past 200 makes no huge string; the REAL it reads as decides.
- **Tests:**
  - `decimals_stored_as_mysql_stores` has 21 new cases (and plain_digits' own): whole numbers up to i64::MAX, 2^63 refused
    (it reads back as ...776000), exponents, `+007.50`, noise from REALs.
  - tests/server.rs **`decimals_past_fifteen_digits`** (PHP mysqli), each refused with 1235:
    - a literal, a prepared string, a bound DOUBLE;
    - an UPDATE that works one out;
    - a CAST.

    The rows keep their exact digits (`12345678901234567.00`, `0.12345678901234500000`), and the
    file passes integrity_check.
  - The dates translation test now expects a literal that is worked out later to go as its text.
  - docs/dialect.md row 25 records the decision.
- **Not run:**
  - sqllogictest (the owner's word). The change is in the MySQL layer's DECIMAL storage
    (mysqlfn.rs, the server's translation), not in SQLite's SQL.
  - Phai ERP's 14 suites. Its amounts are DECIMAL(15,2)-like and well inside 15 digits; worth
    running once before a release.

### Next, in this order
1. Push when the owner says (phai-sql, phai-studio, phai-dbstudio, phai-os). sqllogictest before
   it (the DECIMAL, CAST and UPDATE ... ORDER BY work of these days touches results).
2. The owner's questions in docs/positioning.md section 4 (who first; in-program database,
   company server, or both): they set the next big piece of work.

## 2026-12-07, night: sqllogictest before the push

The owner: "Yes, run and push". sqllogictest over the whole corpus on 77904f8: **622 of 622 files
clean**, 210,786 statements and 5,729,093 queries, none failed (1,466,249 skipped, as before),
161.2 s. Then pushed: phai-sql, phai-studio, phai-dbstudio, phai-os.

### Next, in this order
1. The owner's questions in docs/positioning.md section 4. A proposal was put to the owner this
   night, waiting for their word:
   - first users: Thai small businesses through Phai ERP, then Thai PHP developers, then
     Phai Studio's;
   - where it stands: a MySQL-speaking server whose databases are SQLite files, for the small
     office and offline, not the large web;
   - next: measure writers waiting on each other with ~20 ERP users, and run 2-3 free PHP
     programs (WordPress...) on phai-sql-server; downloading them needs asking.
2. Phai ERP's 14 suites once before a release (not run since the DECIMAL change).

## 2026-12-08: Phai ERP's 14 suites after the DECIMAL change

The owner: "รันเลย". Phai ERP's e2e suites (the scratch clone of 31bca1d, the same ERP as before, its
repository not touched) on **Apache** (a second instance of D:\DesktopServer\apache24 on 8792 from the
copied config, the ERP at /phaierp, PHP 8.4; the machine's own Apache on 80/443 untouched) against
**phai-sql-server built from main cab68e0** (release, on 127.0.0.1:3312 over a fresh data folder with
only the test users, the computer's +07:00 for new databases).

- **All 14 suites pass**, 903 checks, 712 s: 02 39, 03 78, 04 98, 05 99, 06 97, 07 81, 08 182, 09 36,
  10 41, 11 12, 12 39, 13 36, 14 64, 15 1. The same counts as the run of 2026-12-07 morning (its
  section wrote "781 checks"; the suites' own lines add up to 903: that number was a slip).
- So the DECIMAL change (refused past 15 significant digits, literals no longer through a REAL)
  changed nothing the ERP sees: its amounts are well inside 15 digits.
- The server's log had nothing but its start line. Both servers were stopped after.
- Nothing in the code changed; sqllogictest not run (nothing to run it for).

### Next, in this order
1. The owner's word on the positioning proposal (docs/positioning.md section 4; the proposal is in
   the section "sqllogictest before the push" above).
2. Push when the owner says (cab68e0, Studio's AGENTS.md commit, is not pushed yet).

## 2026-12-12: the importer stopped on a line starting with Thai

The owner: "ติดตั้ง phai sql และเปิด phai dbstudio มาให้ฉันลองเล่นดูซิ". Installing on this computer
(D:\PhaiSQL, 127.0.0.1:3307 beside the owner's MySQL on 3306; a Thai sample shop), `--import`
panicked on its first CREATE TABLE: `trimmed[..10]` (looking for `DELIMITER `) cut inside a Thai
letter when an indented line began with a Thai column name (`  ชื่อ VARCHAR(100)`).
- import.rs: `trimmed.get(..10)`. The other fixed slices in src/server and src/bin were read:
  each follows ASCII already matched (a sign, `SELECT`, a protocol header), so safe.
- A panic in `--import` also leaves the new .phdb behind (the clean-up runs only on an error):
  seen here as an empty ร้านค้า.phdb; not fixed yet.
- Test: import.rs `thai_at_the_start_of_a_line`. The import tests pass (4); the whole suite was not
  run (one line); no soak; sqllogictest not run.
- Seen while trying the sample (not fixed): SUM over DECIMAL(10,2) * INT shows `375` where MySQL
  shows `375.00`.
- On the machine: D:\PhaiSQL (phai-sql-server.exe of 1bd334f + this fix not yet built in,
  start-phai-sql.cmd, รหัสผ่าน-admin.txt, data). phpMyAdmin's config.inc.php (D:\DesktopServer\www\
  phpmyadmin) has a second server, "Phai SQL (3307)", cookie login; the file before is
  D:\PhaiSQL\config.inc.php.ก่อนแก้.

## 2026-12-12: phai-sql-server says where it runs (for Phai DB Studio), NOT committed

Stopped on the owner's word (the weekly limit). Uncommitted: `src/server/running.rs` (new), `src/server/mod.rs`
(`pub mod running; pub use running::{announce, running, Running}`), `src/bin/phai-sql-server.rs` (announces after bind).
- Once listening, the server writes `%ProgramData%\PhaiSQL\running\<port>.txt` (address, data folder, pid; elsewhere
  `$XDG_RUNTIME_DIR/phai-sql` or temp's `phai-sql-running`), written whole then renamed, removed when the server ends.
  `running()` reads at most 64 notes, connects to each (400 ms) and keeps only those whose greeting says PhaiSQL; a
  note with nothing behind it, or another program's greeting, is deleted; 0.0.0.0/[::] reached at loopback.
  Tests `notes_found_and_stale_ones_gone`, `everywhere_is_reached_at_loopback` pass. The whole suite was not run.
- D:\PhaiSQL\phai-sql-server.exe was replaced with this build (started from start-phai-sql.cmd, 127.0.0.1:3307) and
  its note is there. A private MySQL 8.0 (scratchpad datadir, port 3310) served Phai DB Studio's test and was
  stopped at the end (start it again for that test).
- Phai DB Studio uses it (its HANDOFF, same day). Still open from before: the port-default proposal (installer picks a
  free port, the server refuses clearly when 3306 is taken) waits for the owner; --import leaves a .phdb after a
  panic; SUM of DECIMAL(10,2)*INT shows 375 where MySQL shows 375.00.

## 2026-12-13: a commit with no journal on disk puts the file back when a write fails (phai-phs's session)

Found by phai-phs's tests of a site's database on a full disk (phai-phs `manual/examples/shop-db/src/site_tests.rs`),
fixed here at the owner's word ("ถ้าเจอปัญหาใดๆ ใน phai sql เราก็แก้ไข แล้ว commit เลย").
- Before: a commit with no journal on disk (a storage given to `Database::from_storage`, or journal_mode MEMORY/OFF)
  whose write failed part way (a full disk) left the file half written: the next read said "the header says 29
  pages, the file holds 25". A file with its journal on disk was already safe (the hot journal puts it back).
- Now `commit` (src/database.rs) keeps the originals of the pages it overwrites in memory first, and when a write,
  the resize or the flush fails it writes them back and cuts the file to its old size before giving the storage's own
  error, as SQLite's in-memory journal does. A crash (power cut) mid-commit can still damage such a file, as in SQLite.
  The journal-on-disk path is unchanged (no copy kept).
- Tests: `tests/full_disk.rs` (a storage that fills, writing the part that fits, as a disk may): inserts until full,
  then more once there is room; an UPDATE of old pages that fails (alone, and as the COMMIT of an explicit
  transaction); a VACUUM on a nearly full disk. Two of the three fail without the fix. The whole suite
  (`cargo test --offline --release`, every test file) passed: 423 tests, 0 failed (in two runs; one earlier run
  lost `speed_fast_clone::server_strict_checks_and_errors_over_mysql_protocol` once when the real mysql.exe dropped
  its login under load, and it passed alone 4 of 4 and in the full run after). No soak (pager.rs, wal.rs, write.rs not changed);
  sqllogictest not run (nothing that decides a query's result changed).
- The uncommitted phai-sql-server work of 2026-12-12 (running.rs and its two lines) was left as it was.

## 2026-12-13: `b'0101'` (Phai Studio's session, for phai-phs's `phs convert-db`)

- MySQL's bit-value literals `b'0101'` / `B'0'` / `0b11` were a syntax error; MySQL 8's SHOW CREATE TABLE writes
  `DEFAULT b'0'` for a BIT column, so a table with one could not be made from a server or a dump. The tokenizer
  (src/server/mysql.rs) makes them a decimal number (`bits`, up to 64 digits; more, or another letter, refused).
  docs/dialect.md row 47; test in mysql.rs (`SELECT b'101', B'0', b'', 0b11, 0bz`). `cargo test --lib server::`:
  45 passed. Only mysql.rs and these docs were touched: the uncommitted phai-sql-server work (bin, mod.rs,
  running.rs) was left as it was.
- phai-phs's `phs convert-db` now uses `import_mysql` to make a phai-sql file from a MySQL server or a dump: Phai
  ERP's 125 tables and seeds (8,957 rows) came through both ways with every value equal to MySQL's.

## 2026-12-14: a DEFAULT worked out inside an INSERT kept the write (Phai Studio's session, for phai-phs)

- A file in WAL mode with a table whose column has `DEFAULT CURRENT_TIMESTAMP` (or any DEFAULT the engine
  works out, `DEFAULT (1 + 2)`): `INSERT` panicked in a debug build at wal.rs `assertion failed: self.writing`,
  and a release build went on writing without the -shm's WRITE lock. `dml.rs` `default_of` runs
  `SELECT <expr>` through `Database::query`; its `ReadGuard`'s drop called `unlock_if_idle`, which, with no
  page changed yet (the first row), ended the INSERT's WAL write (in the rollback modes it lowered RESERVED
  to SHARED the same way). Found by phai-phs: Phai ERP converted to ภาษาไผ่ has `created_at ... DEFAULT
  CURRENT_TIMESTAMP` in every table.
- Fix: `Database::inside()` gives a guard (`Inside`) for the engine's own query inside a statement in
  progress; while one is held `unlock_if_idle` lowers nothing and ends no WAL write; the statement's own end
  does that as before. `default_of` takes it around its query (the only query the engine runs inside a
  statement today: `grep "\.query(" src/sql`).
- tests/nested_defaults.rs: an INSERT with such defaults in wal, delete, truncate, persist and memory modes
  (one row, several, with `?`, inside BEGIN ... COMMIT and a ROLLBACK, integrity_check, read again by a new
  connection), and a second connection refused while the first's transaction holds the write. Both failed
  before the fix (the panic), pass after.
- Only database.rs, dml.rs, this file and the new test were touched: the uncommitted phai-sql-server work
  (bin, mod.rs, running.rs) was left as it was.
- Whole suite (`cargo test --no-fail-fast`): 426 passed, 3 failed, none about this change.
  - `deep_sql::refused_not_overflowed_on_a_small_stack` fails the same with this change taken out (`plus(200)` on a
    1 MB thread is refused as "nested too deeply" in a debug build): it is so since 5c91d55, left for phai-sql's
    session.
  - `server::decimals_past_fifteen_digits` and `server::the_mysql_command` (the real mysql.exe, under the full run's
    load) passed alone 2 of 2.

## 2026-12-15: status moved out of the blueprint (Studio's session)

The blueprint is now the design only (D:\Project.Rust\CLAUDE.md, "A blueprint is the design only"); the orders it held are in docs/decisions.md. The status text it held, word for word:

> ### Where each stage stands (2026-12-02)
>
> Every stage of this blueprint is done; what is left in each is in the last column. The details
> are in HANDOFF.md (its sections of the same dates), the measured numbers in docs/facts.md. Since
> 2026-11-29 Fable 5.2 has reviewed the code in four steps (1 Gemini's fast paths, 2 the storage
> code, 3 the server, 4 the SQL layer) and every confirmed finding was fixed or refused clearly;
> what each step left is in its HANDOFF section.
>
> | Stage | State | Left |
> |---|---|---|
> | 1 Read any SQLite file | Done | nothing |
> | 2 SQL that reads | Done; sqllogictest 622 of 622 files, 0 wrong (2026-12-02, after the day's changes); reads 0.3-0.6x SQLite's time at 10M rows (2026-11-30). 2026-12-02: review step 4's silent differences fixed; ANALYZE (stat1, stat4) and PRAGMA optimize; rows in SQLite's order for one-table scans (covering indexes) and window queries; JSON5; timediff(); keywords as names | Phai Studio browsing a .phdb (outside this repo); row order of joins and IN on an index (SQLite's join planner); PRAGMA optimize where SQLite's answer hangs on its planner |
> | 3 Writing, rollback journal | Done; spilling, the 100M-row insert within 35 MB; at 10M rows insert 0.85x SQLite's time, update a tenth 0.39x, delete a tenth 0.26x (2026-11-30, one run: not for the website yet) | peak memory 51 MB against SQLite's 15 MB |
> | 4 WAL, more than one user | Done on Windows; on Linux the server runs in an Alpine VM (fdatasync, folder sync, a unix socket) | Unix: two connections in one process can take the -shm's DMS lock (fcntl locks are a process's) and clear a live -shm; the hour-long test and the crash tests not run on Linux |
> | 4.5 Encryption (SQLCipher 4) | Done, the encrypted crash test too; the ORDER BY sorter's runs sealed (AES-256-GCM, a key per sort) since 2026-12-02 | nothing |
> | AI agents and private data | Done: limits, safe mode, the audit log, backup_to, private columns masked, roles, the tables chosen per AI, Share a copy; review step 4 closed leaks of the masking (views of `SELECT *`, result aliases, GROUP BY by position) | field encryption with the user's key (set aside by the owner) |
> | 5 The server (MySQL's protocol) | Done: phai-sql-server (PhaiSQL Server) with a version; handshake, caching_sha2 (fast and full, the password a slow salted hash on disk), TLS by SChannel and by rustls with RustCrypto (PEM, every system), COM_QUERY, prepared statements; mysqldump round trip; runs on Linux (review step 3 fixed its security findings) | TLS on unix (a crate: a download); client certificates; MySQL functions clients send (REPEAT...); other clients (HeidiSQL, DBeaver); still called a preview |
> | 6 phpMyAdmin | Done (2026-11-29): every page, user accounts included; 5.2.3 from `D:\DesktopServer` (Docker not needed, the owner's word) | its Tracking page needs phpMyAdmin's own configuration storage (the same on MySQL) |
> | After that, when people ask | Window functions, triggers, WITH RECURSIVE, COLLATE THAI (in queries) done | stage 7 below (2026-12-02): FTS5 (trigram first), vectors and RAG that keeps to each user's rights, Thai word splitting (the word list's download approved 2026-12-02); an index on COLLATE THAI (the owner's call: proposed as an opt-in, Phai-only file); a bytecode executor only when a benchmark asks for it |
>
>
>
> ### Stage 1: read any SQLite file (written 2026-11-27)
>
> ### Stage 2: SQL that reads (written 2026-11-27; what is left is in HANDOFF.md)
>
> ### Stage 3: writing, with the rollback journal (written 2026-11-27; what is left is in HANDOFF.md)
>
> ### Stage 4: WAL and more than one user (written 2026-11-27: locks, WAL reading and writing, checkpoints in all four modes, the crash test in WAL mode, and the hour of random work with SQLite passed on Windows; unix locks written but not yet run; see HANDOFF.md)
>
> ### Stage 4.5: encryption (2026-11-27: the page codec checked against SQLCipher 4.6.1 both ways, key slots, re-key; encrypting an existing file and the encrypted crash test done 2026-11-28, see HANDOFF.md)

Also changed in the blueprint, by blueprint-conflicts.md 4, 4ข, 15, 20: stage 5 now names the server's door certificate (phai-os docs/cert/README.md), not yet written for phai-sql-server; RustCrypto and rustls give way to phai-os's phai-crypto / phai-tls once certified; Phai-only parts (an index on COLLATE THAI, the Thai tokenizer table) are opt-in and rebuilt from the plain tables.

## 2026-12-15: when does phai-sql get busy (Studio's session, at the owner's word)

`examples/busy_load.rs` (`cargo run --release --example busy_load -- 3 [--wal]`): N threads, each its own
connection to one `.phdb`, small transactions (BEGIN + 5 INSERT + COMMIT) for 3 s; then (WAL) 1 writer
beside R readers. Every run appends its rows to `docs/load-history.csv` (date, commit, machine, numbers,
build), never overwriting. `tests/busy_load.rs` (0.2 s): a held write lock gives `Error::Busy`
("database is locked: ...") after the busy timeout (150 ms set), nothing hangs, WAL readers still read.

Measured on this PC (Windows 11, MONRAK-NOTEBOOK, 22 threads, release, busy timeout 5000 ms, 3 s per step,
second run; the first run's rows are in the CSV too):

| writers | rollback tx/s | p50 / p99 / max ms | WAL tx/s | p50 / p99 / max ms |
|---|---|---|---|---|
| 1 | 618 | 1.2 / 3.2 / 115 | 3,935 | 0.1 / 1.6 / 35 |
| 2 | 605 | 1.3 / 3.2 / 1,925 | 6,883 | 0.1 / 0.4 / 2,997 |
| 4 | 616 | 1.1 / 3.5 / 3,168 | 5,296 | 0.2 / 0.5 / 3,001 |
| 8 | 494 | 1.1 / 4.7 / 3,878 | 4,299 | 0.2 / 0.6 / 3,003 |
| 16 | 448 | 1.6 / 951 / 3,279 | 2,966 | 0.2 / 1.6 / 3,222 |

WAL, 1 writer beside readers: 1 / 4 / 8 readers read 13,316 / 31,711 / 73,659 times a second (count(*) +
a point lookup), longest read 13 / 34 / 20 ms, writer still 3,268 / 2,931 / 1,928 tx/s, no Busy anywhere.

What it shows: no `Error::Busy` in 3 s at any N, and the file always ok (integrity_check, rows = committed).
But **writers are not served fairly**: from 2 writers on, some connections commit 1 transaction in the
whole 3 s while one or two commit thousands (per thread, WAL 16: `[1, 1, 1, 1, 958, 1, 581, ...]`). The
"max" column is that starved wait. The waiter sleeps on a growing back-off (`DELAYS` in
src/database.rs) while the one that just committed takes the lock again at once, so a run longer than
the 5 s timeout would give the starved ones Busy. Total throughput falls only a little with N; the cost is
the starved connection's wait. Next (a gap to mend): a fair turn for waiting writers (e.g. a short
first delay, or a ticket in the -shm / a named lock), then run busy_load again and compare in the CSV.

## 2026-12-15: fair turns for writers, started, not finished (Studio's session, at the owner's word)

Stopped partway at the owner's word. **Nothing of it is committed**: the code below is in the working
tree only (`src/turns.rs` new, `src/database.rs` and `src/lib.rs` changed). It builds (release,
`cargo build --release --example busy_load`, no errors), but **no test has been run on it yet**.

Done (uncommitted):
- `src/turns.rs`: a process-wide line per file (key: the canonical path), first come first served.
  Each waiter has its own Condvar and only the new front is woken (hand-over O(log n), no back-off
  sleep); a `Turn` guard leaves the line on drop (panic, dropped connection, busy timeout ran out);
  a file's entry is removed when its line is empty. Two unit tests inside (order of service and
  removal of empty lines; a panic holding a turn hands it on).
- `src/database.rs`: fields `turn_key` (canonical path, found at the first write) and `turn`.
  `take_write_lock` (rollback) and `begin_wal_write` (WAL, its loop moved to `wal_write_lock`) take
  the turn first, waiting what is left of the busy timeout; a connection already reading in its
  transaction only tries (no wait, Busy at once, as before). The file locks are taken exactly as
  before, so other programs see the same protocol. `release_turn` hands the turn on once no write
  lock is held: at the end of `unlock_if_idle` and on every failed try.

Left:
1. Run the unit tests (`cargo test --lib turns`) and tests/busy_load.rs, tests/concurrency.rs,
   tests/journal_modes.rs; check that no path lowers the write lock without `unlock_if_idle`
   following (a stale turn would make this program's other writers wait their busy timeout).
2. A short fairness test (8 writers ~1 s: every writer commits a fair share, none starved).
3. `cargo run --release --example busy_load -- 3` and `-- 3 --wal`, compare with the rows of
   2026-12-15 15:42-15:43 in docs/load-history.csv (before: max wait ~3 s from 2 writers up, per-thread
   counts like `[1, 1, 1, 1, 958, 1, 581, ...]`).
4. The whole suite once, then commit by file name.
Not measured yet: no "after" rows exist in docs/load-history.csv.

## 2026-12-15: fair turns for writers, finished (Studio's session, at the owner's word)

The section above, carried to the end. `src/turns.rs`, the wiring in `src/database.rs`, `mod turns`
in `src/lib.rs`. Every place that lowers a write lock was looked at: the RESERVED/EXCLUSIVE of a
rollback journal and the WAL's write end only come down in `unlock_if_idle` (which now hands the turn
on), on the failed tries of `take_write_lock` / `begin_wal_write` (which hand it on too), and in
`Drop` (the turn field drops with the connection). The other unlocks (`take_shared`'s error path,
open, `to_rollback`'s error path) lower only SHARED, which holds no turn.

Tests: `turns::tests` (2, 0.13 s), tests/busy_load.rs gains `writers_take_fair_turns_{rollback,wal}`
(8 writers for 1 s: the fewest commits at least a quarter of an even split, no transaction over
500 ms; 4 tests 1.05 s). With the turns switched off for a try they fail as they should:
`starved: [1, 1, 1, 1, 1, 1, 23, 560]` (rollback), `[926, 15, 1, 1, 1, 2, 922, 1]` (WAL).

busy_load, release, 3 s a level, rows of 2026-12-15 16:01 (commit 6423c7c + this change) in
docs/load-history.csv against the rows of 15:42-15:43 (before):

| mode | writers | tx/s before | tx/s after | longest tx before (ms) | after (ms) | per thread after |
|---|---|---|---|---|---|---|
| rollback | 1 | 831 / 618 | 595 | 130 / 115 | 147 | [1843] |
| rollback | 4 | 803 / 616 | 476 | 3077 / 3168 | 329 | [217, 0, 1012, 217] (see below); again: [256, 257, 251, 251] |
| rollback | 16 | 760 / 448 | 519 | 3176 / 3279 | 455 | 111-112 each, a few 64-73 |
| wal | 1 | 3935 | 4856 | 35 | 7 | [14587] |
| wal | 4 | 5296 | 2499 | 3001 | 22 | [1872, 1877, 1876, 1885] |
| wal | 16 | 2966 | 2226 | 3222 | 132 | 418-420 each |

The longest wait fell from about 3 s (5 s timeout in reach) to 0.1-0.5 s, and every writer gets
its share. The price: total WAL throughput with several writers is lower (4 writers 5296 -> 2499
tx/s), since each hand-over wakes another thread instead of the same one going on; the rows are the
same work done fairly. No Busy, no other error, integrity_check ok and every committed row in the
file in every level.

Left (a gap seen, not mended): in the first rollback run one of 4 threads committed 0 and had no
Busy: it was still opening (open and reads take SHARED with the back-off of `DELAYS` and are not in
the line), and in rollback mode a stream of writers handing over at once leaves few moments without
PENDING/EXCLUSIVE. A second run was fair. Next: let a reader or an opener of this program that has
waited take a place in the line too (or writers yield to a waiting reader of the same file), then
busy_load again. (A second short run, 2 s a level, rows 16:16 in the CSV, showed it once more at 8
writers: `[129, 129, 80, 71, 128, 129, 8, 128]`; 4 and 16 fair, longest 27 ms and 504 ms; WAL 1/4/16:
7091/3091/3312 tx/s, longest 10/20/122 ms.) The readers_beside_1_writer row with 1 reader read slower in
the 3 s run (1748 reads/s, longest 1440 ms) but not in the 2 s run (5252, 11 ms): noise, readers take
no turn.

Tests run for this change (the rule "test what was changed"): lib (81, 21-25 s, turns' 2 among them),
tests/busy_load.rs (4, 1.05 s), concurrency (5, 6.2 s), journal_modes (4, 3.2 s), journal_sqlite (4),
savepoint (4): all pass. The whole suite was not run to its end (stopped at the owner's word: too
long). What it showed before it was stopped: **over the 1-minute rule: tests/crash_encrypted.rs
(222-248 s)**; under it but slow: ai_safety (32-36 s), lib (21-25 s), auto_vacuum (9-10 s).
**tests/deep_sql.rs `refused_not_overflowed_on_a_small_stack` fails, before this change too** (checked
on 6423c7c with the change stashed): a debug build overflows the 1 MiB thread at line 64 (`parens(20)`
or `plus(200)` after the deep ones); not mended here, next for phai-sql's session.

## 2026-12-16: deep statements on a small stack, a debug build's crash mended (phai-sql's session)

`tests/deep_sql.rs` `refused_not_overflowed_on_a_small_stack` failed in a debug build (the last
section's finding): on a 1 MiB thread `SELECT ((((...1))))`, 20 levels, was refused as "nested too
deeply". Looking into it found worse: **`SELECT 1+1+...` of 200 terms ended the whole process with
STATUS_STACK_OVERFLOW** on that thread. `window::resolve_named`, which the parser runs over every
result column (windows or not), recursed without checking the stack, about 6 KB a level in debug,
and the height limit (`stack::expr_depth_limit`, 2560 B a level) let 201 levels through. A 1 MiB
thread is what a Windows program's main thread has, so a debug build of a Phai program running a
query there could crash on a long generated expression. Release builds were not tried on the old code.

Why so deep in debug: the recursive functions were each one big `match`, and a debug build gives
every local of every arm its own slot, so the frame was the sum of all arms. Measured per level
(debug, the address of `stack::check` from call to call): the parser's chain `expr_any_height` ->
`unary` 33.4 KB and `primary` 20.3 KB (one level of parentheses about 55 KB), the compiler
`Compiler::expr` 30.3 KB, the evaluator `Runner::eval` 21.2 KB.

What changed (no behaviour change; the arms moved, not rewritten):
- `src/sql/window.rs`: `resolve_named` checks the stack (`stack::check()?`) and builds the spec
  apart (`spec_of`), 3.6 KB a level now.
- `src/sql/parser.rs`: `equality`'s IS / IN / LIKE / BETWEEN tails are methods of their own
  (`is_tail`, `in_tail`, `like_tail`, `between_tail`); `primary`'s parameter, parentheses, CASE,
  CAST, RAISE and function call too (`param`, `paren_primary`, `case_expr`, `cast_expr`,
  `raise_expr`, `func_call`).
- `src/sql/exec.rs`: `Compiler::expr` and `Runner::eval` are a short `match` that hands each kind of
  node to its own method (`expr_bin`, `expr_func`, ... / `eval_func`, `eval_case`, ...);
  `bin_typed` and `binary_values` hold what is done after a binary operator's two sides, so the
  frame kept while the sides are worked out is small.
- `src/stack.rs`: PER_LEVEL's comment says which walks check the stack and which rely on the height
  limit; those (`height`, `has_window`, `has_agg`) measured at up to 1.1 KB a level in debug, under
  the 2560 B the limit assumes.

Debug, stack high-water (TEB StackBase - StackLimit) on a 64 MB thread, per level between 10 and 30
levels: parentheses 29.7 KB (was about 55), `abs(abs(...))` 30.9 KB, CASE in CASE 27.9 KB,
subqueries 58 KB; `1+1+...` 3.7 KB, NOT 3.7 KB, `||` 3.5 KB, unary minus 3.1 KB, OR in WHERE and
GROUP BY x+1+... 2.7 KB. A plain `SELECT 1` 108 KB in all.

New test `every_depth_answers_or_refuses_on_a_small_stack` (1 MiB thread, 12 shapes of tree, 1 to
1000 levels): each depth gives an answer or a clear refusal, never an overflow, and every shape
answers at least 5 levels. On the old code it ends the test process with STATUS_STACK_OVERFLOW;
now it passes, debug 0.5 s, release 0.1 s. The deepest answered, debug / release: parentheses
20 / 75, `+` `~` NOT `-` `||` 200 / 250, `abs()` 20 / 100, CASE 30 / 100, OR in WHERE and GROUP BY
250 / 250, subqueries 10 / 50, `x IN (...)` 30 / 250. The two older tests pass in debug again.

Not done: release speed after the split is not measured (the machine was busy with other sessions'
builds and a QEMU VM): the moved arms are private methods called from one place each, which the
release build may inline back, but `bench_db` should be run on a quiet machine before saying so.
sqllogictest was not run (only at the owner's word), though the parser and the executor changed.
Subqueries still cost about 58 KB a level in debug (the SELECT's parsing and planning).

## 2026-12-16: the engine certificate, its limits part (phai-sql's session)

The owner asked which standards users can be told phai-sql follows, then: start the certificate
from the limits, write it into the blueprint, and check whether every item is done.
`docs/cert/engine.md` (Thai, in the form of phai-os docs/cert/README.md) lists the standards
(file format, SQL, SQLCipher 4, WAL), the 15 limits of sqliteLimit.h, robustness and outside
suites, each row with its test and its result. The blueprint gained "The standards it follows,
and its certificate"; docs/decisions.md the order.

Limits brought to SQLite 3.54.1, each in SQLite's words (found by a test that runs every case on
both engines, now `tests/limits.rs`, 11 tests):
- SQLITE_MAX_LENGTH: randomblob(n > 1e9) refused (it made 1 GB before); every scalar function's
  result checked (`func::within_length`); `||` checked before the text is joined; SQL text over
  1e9 bytes refused by the lexer ("statement too long").
- SQLITE_MAX_COLUMN 2000: table columns, ALTER ADD COLUMN on a full table ("too many columns on
  sqlite_altertab_X", as SQLite says it), index columns, result sets after `*` (the queries the
  engine makes for UPDATE/DELETE, columns without text, are not counted), VALUES as a query and
  multi-row INSERT VALUES, ORDER BY, GROUP BY, UPDATE's SET list.
- COMPOUND_SELECT 500, FUNCTION_ARG 1000 (refused while parsing, before "no such function"),
  VARIABLE_NUMBER 32766 ("variable number must be between ?1 and ?32766" replaced "parameters are
  numbered from 1"; "too many SQL variables"), LIKE_PATTERN_LENGTH 50000 (in LIKE/GLOB and like()/
  glob(), only when a row is matched, as SQLite), 64 tables in a join, 200 FROM terms.
- TRIGGER_DEPTH 1000: the message is now "triggers nested too deep"; an ON DELETE CASCADE chain
  stops at the same row as SQLite (fkey counts one level fewer: SQLite's frames include the last
  row's empty action); both trigger and FK nesting check the stack.

Found and fixed on the way:
- GLOB was a recursion per pattern character: `GLOB '*' x 50001` overflowed the stack, and many
  stars were exponential. Rewritten as LIKE's loop (one star backtrack).
- A join of 201 tables overflowed the stack (13 KB a level in debug): limits plus a stack check.
- random() / randomblob() came from an xorshift seeded by the clock: one value told the next.
  Now from the kernel (getrandom, 4 KB buffered per thread, each byte used once), as SQLite's own
  ChaCha20 seeded by the system.

Not whole (each refused clearly, nothing differs silently): PRAGMA max_page_count (Unsupported),
ATTACH (Unsupported, so its limit of 10 is not reached), parser depth (refused around 480
parentheses on an 8 MB stack, SQLite takes 2500).

Tests: `tests/limits.rs` 11 pass in debug (20 s). The long test (`PHAI_LONG_LIMITS=1`, about 3 GB)
passes in release (237 s); in debug it is too slow (making 600 MB strings by function).
sqllogictest not run (the parser, exec and functions changed: it should be, at the owner's word).

Also on the way: the server tests failed under load ("Error while receiving public key", "Lost
connection to MySQL server during query"): the server's 3072-bit RSA key took 8.3 s in a debug
build and the client stopped waiting. Cargo.toml now optimizes `rsa`, `crypto-primes` and
`crypto-bigint` in debug builds (release unchanged): 0.3 s. A machine crash during a build left
corrupt incremental objects (LNK1123); `CARGO_INCREMENTAL=0` builds past them.

The whole suite (debug, `-j 4`, 4 test threads, CARGO_INCREMENTAL=0): 73 test binaries, 447 tests
passed, 0 failed, doc-tests included. busy_load's `writers_take_fair_turns_rollback` passed this
time; it failed in the run before ("starved: [20, 20, 21, 20, 19, 19, 0, 2]"): the known gap of
2026-12-15 (a thread still opening the file is not in the turn line), not from this work.
Studio's garden check: nothing about phai-sql.

sqllogictest on this code (a25f6e4, at the owner's word, release): 622 of 622 files clean,
210,786 statements and 5,729,093 queries, none failed, 1,466,249 skipped (as before); 187.4 s.
docs/cert/engine.md updated: the SQL row passes on the current code; fuzzing is what is left to
run again.

Fuzzing on this code (cargo +nightly fuzz, ASan): `sql` 36,402 runs, `sidecar` 10,713, `mysql`
265,607, an hour each, nothing found. `file` found one after about 30 minutes: a damaged file
whose DELETE (the fast DML path) changed page 2,195,765,378 of an 8-page file, and the commit grew
the storage toward 1 TB. The commit now refuses a changed page past the file's end as damaged
("database disk image is malformed", as SQLite), before writing anything (c1e9f2a; test
`a_changed_page_past_the_end_of_the_file` in tests/integrity.rs with the found file in
tests/found/). After the fix: the 10-minute soak OK (rollback and WAL, integrity_check ok), the
write-path tests pass (write, wal, journal_modes, auto_vacuum, vacuum, savepoint, full_disk, spill,
crash_encrypted 940 s), and `file` ran again for 3 hours: 643,748 runs, nothing found.
docs/cert/engine.md: the fuzz row passes on the current code.

## 2026-12-16: fair turns for readers and openers (phai-sql's session)

The gap of 2026-12-15 mended: a reader or an opener of this program that cannot get SHARED at once
(a writer's PENDING or EXCLUSIVE, rollback mode) now takes a place in the writers' line
(src/turns.rs) and waits to be first; there it tries again at once, keeps the place only while
another program's lock keeps it out, and leaves the line as soon as it holds SHARED. Before, it
slept its back-off (up to 100 ms a try) while writers handed the turn on at once, and rarely met a
moment to get in. A reader that gets SHARED at the first try never touches the line, so a free file
costs nothing more. `src/database.rs`: `line_key`, `wait_in_line`, the SHARED loops of `build`
(open) and `take_shared` (a connection that already holds the turn as a writer does not queue
twice); `take_turn` uses the same key.

What if: the same thread holds the turn through another connection (EXCLUSIVE in an open
transaction): the reader waits its busy timeout and gets Busy, as before; a reader never holds a
lock while it waits in the line, so it cannot hold up the writer in front of it; in-memory storage
has no line; WAL readers are not held up by writers and are left as they were (their -shm read
lock loop unchanged).

Test: tests/busy_load.rs `readers_and_openers_take_fair_turns_rollback`: 4 writers and 4 readers
that open the file anew for each read, for 1 s: every reader reads at least 10 times and no read
waits 500 ms. It failed on the code before (`a reader starved: [4, 2, 1, 5], longest 1.13 s`); with
the change busy_load's 5 tests passed 6 runs in a row on a busy machine (90 % CPU from other
sessions), `writers_take_fair_turns_rollback` (which failed now and then: its writers open the file
in the loop's first moments) among them. Also run (debug, -j 4, 4 threads): lib 81, concurrency,
journal_modes, journal_sqlite, savepoint, wal, integrity, restore, vacuum, write, spill, full_disk:
all pass. The busy_load example's rows were not measured again (the machine was busy).
docs/cert/engine.md: the row passes.

## 2026-12-16: speed before and after the day's work (phai-sql's session)

288d3de (before the deep-statement, limits, fuzz and fair-reader work) against 26d55d9, release,
taken in turns, 3 runs each (`bench_db 1000000`; `bench_write 1000000 --only ours`, and `--only
sqlite`). The machine was quiet for the first runs and busier by the third (SQLite's own insert
went from 9.6 s to 28.5 s), so the best of each side is compared and nothing goes into facts.md.

Reads, phai-sql, best of 3 runs (ms), old / new: id 0.03 / 0.03, indexed name 0.02 / 0.03, name
range 0.04 / 0.07, first 50 0.03 / 0.06, id range 0.05 / 0.06, count(*) 5.72 / 5.40, sum and avg
44.05 / 41.03, filter 38.59 / 43.19, group by month 155.0 / 182.0, sort top 10 34.24 / 38.05.
Against SQLite in the same run the ratios are the same before and after (0.1x-0.6x).
Writes, best of 3 (ms), old / new: insert 7925 / 7907, update a tenth 662 / 782, delete a tenth
415 / 417; peak memory 22 MB both.

No change beyond the noise, with one to look at again on an idle machine: group by month, 155 ms
before and 179-182 ms in the quiet runs after (the stack checks and the split of eval into methods
are the likely places). The old build is at the scratchpad's old-target until then.

## 2026-12-16: ATTACH, phase 1: reading attached files (phai-sql's session, at the owner's word)

docs/attach.md is the plan (four phases). Phase 1 is done: ATTACH and DETACH, read-only.

As SQLite does it (attach.c read from SQLite's public-domain source; every message checked against
SQLite):
- `ATTACH [DATABASE] file AS name`: a file (opened or made), ':memory:' or '' (a new one in
  memory); each argument an expression, a bare name standing for its text, NULL for ''. Errors:
  "too many attached databases - max 10", "database X is already in use" (main and temp too),
  "unable to open database: F", the text encoding check. `KEY` and an encrypted main file are
  refused clearly (phase 4).
- `DETACH [DATABASE] name`: "no such database: X" (temp too, until the temporary database exists),
  "cannot detach database main", "database X is locked" once the transaction read that file.
- Slots as SQLite's iDb: 0 main, 1 temp, 2 and on attached; `Table::db` carries it; DETACH numbers
  the later ones again. `PRAGMA database_list` lists temp once it exists and the attached ones;
  `table_list` lists their tables.
- Names: `aux.t` in FROM, unqualified names in the order temp, main, attached; `aux.t.c` (the
  qualifier keeps the database apart from a table named "x.y": ast::schema_qualified); `main.t`
  in FROM is main's even beside a TEMP t; `main.t JOIN aux.t USING (k)`; `aux.sqlite_schema`.
- Each attached file is a whole Database of its own. A run keeps a copy of the list of Rc's, its
  scans borrow the pagers from there, so a DETACH frees nothing still read and nothing grows with
  ATTACH/DETACH repeated (300 rounds tested). A file's read lock is taken when a statement first
  uses it and held until the connection's own read ends (to COMMIT inside a transaction).
- While anything is attached, no SELECT or DML plan is kept (another program may change that
  file's schema, which main's cookie doesn't show); ATTACH and DETACH forget the kept plans.
- Every change in an attached file (DML, CREATE, DROP, ALTER, also through an unqualified name)
  and a view of one are refused before anything is done ("a later stage"). Writes naming a
  database that isn't attached now get SQLite's words ("unknown database X" for CREATE, "no such
  table: X.t" for INSERT/UPDATE/DELETE/ALTER/DROP, DROP ... IF EXISTS does nothing); before, all
  said "unknown database X".

Tests: tests/attach.rs, 8 tests against SQLite (reading, names and the limit, a file that can't be
opened, DETACH in a transaction, changes refused with the files untouched, writes to an unknown
database, 300 attach/detach rounds, another program changing the attached file in WAL mode with the
file attached twice). The whole suite (debug, -j 4, 4 threads, --no-fail-fast): 75 test binaries,
457 tests passed, 0 failed. sqllogictest was not run (parser, exec and dml changed: it should be,
at the owner's word). docs/cert/engine.md: the ATTACH limit passes, 13 of 15.

Found on the way: busy_load's fairness tests bounded the waits at a fixed 500 ms and the reads at
10 a second; with other sessions' builds at 75 % CPU a commit took 20-200 ms and they failed on the
code before this work too. Their bounds now grow with the time a commit took in the run. Not
mended: in 3 of about 20 runs under that load the share check failed once (`[1, 2, 10, 45, 0, 0,
8, 9]`: two writers with no commit in the second), the mode not known then (the message names it
now). The next run on a loaded machine shows which; then find why a writer in the line gets no
turn.

Next for ATTACH: phase 2 (docs/attach.md).

## 2026-12-16: ATTACH, phase 2: writing attached files (phai-sql's session, at the owner's word)

docs/attach.md, phase 2. What an attached file's tables and indexes take is done; its views and
triggers, its foreign keys while enforced and kept plans stay for the rest of the phase, refused
clearly.

As SQLite does it (checked statement by statement against SQLite):
- The writer (`dml::W`) has a slot: 0 main, 1 temp, 2 and on attached; `W::target()` is that
  database, its pager, schema, page size and record format (`usable`, `small_ints` are cells now:
  an attached file's page size may differ). `W::pin` holds the attached list as the statement
  began, as a run's does. `target_slot` picks the database: the qualifier (`aux.t`), else where the
  name is found (temp, main, attached). The writer looks names up in an attached database alone
  (`W::table_rc`, `cached_table`, `cached_index`), and its own queries of the table name the
  database (`W::src_schema`), so main's `t` is never written for aux's `t`.
- INSERT (also ... SELECT from main), UPDATE, DELETE, OR IGNORE / OR REPLACE, UNIQUE failures;
  CREATE TABLE (WITHOUT ROWID, AUTOINCREMENT with its own sqlite_sequence, ... AS), CREATE/DROP
  INDEX, DROP TABLE (IF EXISTS); ALTER TABLE ADD / RENAME TO / RENAME COLUMN / DROP COLUMN;
  REINDEX of a named index or table. The schema text stored is SQLite's (no `aux.`).
- Transactions: `Database::begin_write_in(k)` takes the attached file's own write lock (its read
  first) and keeps it, as its own explicit transaction, to the connection's COMMIT or ROLLBACK
  (`commit_attached`, `rollback_attached`). Statements' undo records and savepoints cover every
  attached file (`Savepoint` carries their snapshots). One transaction changes main (with temp)
  or one attached file (with temp); a second file is refused before anything is written to it
  (phase 3: the super-journal).
- `PRAGMA schema.x`: the parser keeps the schema (`Stmt::Pragma::schema`), `Database::pragma_in`
  answers: main's as before, temp's and an attached file's asked of that database for the pragmas
  that read (table_info ... journal_mode), table_list filtered to it; integrity_check and
  quick_check with no name check every database (SQLite's do).
- `main.t` and `temp.t` in changes: the parser keeps them (`target_name`), `resolve_qualified`
  takes the name off when the bare name finds the same table (so the kept plans still serve),
  else the writer looks in that database alone (`W::named`).

Found and mended on the way:
- `INSERT INTO main.t` with a TEMP `t` beside it wrote the TEMP table (the parser dropped `main.`);
  `INSERT INTO temp.t` with no TEMP `t` wrote main's. Both as SQLite now.
- `PRAGMA table_list` listed tables in sqlite_schema's order and left out temp; SQLite walks each
  schema's hash (and always shows temp's sqlite_temp_schema). It uses `TblHash` now, which each
  database keeps for itself (TEMP's begins with sqlite_temp_master). `PRAGMA main.table_list`
  lists main only.
- ANALYZE with no name while files were attached analyzed main alone (SQLite analyzes every
  database): refused clearly now, as ANALYZE of an attached file is.
- ALTER TABLE's checks (a name taken, triggers, DROP COLUMN's indexes, AUTOINCREMENT's counter on
  RENAME) read main's schema for a TEMP table too: they read the table's own database now.
- An attached file asked something itself (`PRAGMA aux.integrity_check`) failed with "no such
  table": its tables carry its slot; a database now knows its own slot (`Database::slot`).

Tests: tests/attach.rs, 14 tests against SQLite (6 new: writing, ALTER/REINDEX, pragmas, main and
temp named in changes, transactions, what is still refused, another connection kept out while the
file is written and seeing the commit).
- Not done, refused clearly: views and triggers of an attached file, its foreign keys while
  enforced, ANALYZE of it, `PRAGMA aux.x = v`, REINDEX of every database when an attached file
  has indexes; with the audit log on, a change in an attached file is refused too (the log's row
  goes in main: two files). No plan is kept while a file is attached (the speed work left).

The whole suite (debug, -j 4, 4 threads, --no-fail-fast): 75 binaries, 461 passed, 2 failed: two
server tests whose PHP lost its connection at connect while other sessions built ("server has gone
away"); tests/server.rs again with one thread: 13 of 13 pass. sqllogictest was not run (parser,
exec, dml changed: at the owner's word). Studio's check: nothing about phai-sql.

## 2026-12-16: ATTACH, views and triggers of attached files (phai-sql's session, at the owner's word)

As SQLite does it (attach.c's DbFixer, trigger.c, select.c read from SQLite's public-domain source;
checked statement by statement against SQLite):
- A view of main or of an attached file finds the names in it in its own database alone; a TEMP
  view as anywhere (`Compiler::fixed`, `view_source`). Unqualified names are looked up database by
  database, each one's tables and views together (temp, main, attached: a main view before an
  attached file's table of its name). A missing table inside such a view: "no such table: aux.x".
- CREATE VIEW in an attached file; a view (or trigger) not TEMP that names another database's
  object: "view v cannot reference objects in database main" (`ast::each_source` walks every
  FROM of a query, subqueries and CTEs too; `W::own_names_only`). DROP VIEW there.
- Triggers: CREATE TRIGGER aux.tr ON t (t must be aux's: "no such table: aux.t"; `ON main.t`
  from aux: the cross-database error), DROP TRIGGER, firing on the file's writes: the TEMP
  triggers, then the table's own database's (`trigger_schemas`). While a trigger of main or of a
  file runs, `Database::fixed_names` holds its slot: its statements' targets and their queries
  (WHEN, INSERT ... SELECT, subqueries) find names there alone. INSTEAD OF triggers on an attached
  file's view.
- `PRAGMA table_list` counts a view's columns in the connection, in the view's own database.

Found and mended on the way:
- A main view, or a main trigger's statements, read or wrote a TEMP table that hid main's table of
  that name; SQLite's read main's. As SQLite now.
- A TEMP table's writes fired main's triggers on a main table of the same name (and a main
  table's, TEMP triggers meant for the TEMP table): each database's triggers now fire on its own
  table only.
- `INSERT INTO aux.v` on a view of an attached file said "no such table"; SQLite's "cannot modify
  v because it is a view" (or the INSTEAD OF triggers) now.
- SHOW CREATE TRIGGER (the MySQL server) shows the table's name alone when the trigger was
  written `ON main.t`.

Still refused clearly: a TEMP trigger on an attached file's table; the rest as the section before.
Tests: tests/attach.rs, 16 against SQLite (views_of_an_attached_file,
triggers_of_an_attached_file new).
Also tests/attach.rs main_and_temp_tables_of_one_name (17 in all); the build before this change
gave "main t 1" in the TEMP log for an insert into the TEMP t (main's trigger fired), SQLite none.
The whole suite (debug, -j 4, 4 threads): 75 binaries, 456 passed, 9 failed, all in tests/server.rs
(PHP and mysql clients losing their connection while other sessions built); tests/server.rs with
one thread: 13 of 13. sqllogictest not run (exec, parser, dml changed: at the owner's word).

## 2026-12-16: sqllogictest after ATTACH phase 2 (phai-sql's session, at the owner's word)

On ca3c0fa (ATTACH phase 2 with views and triggers of attached files): 622 of 622 files clean,
210,786 statements and 5,729,093 queries, 0 failed, 1,466,249 skipped (other databases' records),
169.6 s in release. The same counts as the run before ATTACH. docs/cert/engine.md's row now names
this code.

## 2026-12-16: version 0.2.0, Windows, Linux x86_64 and, new, Linux ARM64 (phai-sql's session, at the owner's word)

The owner: "phai sql เอง ก็จะ อัพเวอร์ชั่นด้วย", "compile ทั้ง windows และ linux ด้วย", then ARM64 ("เห็นด้วย จัดไป"),
and "อธิบายให้ user เข้าใจด้วย". The speed against SQLite and MySQL is measured tomorrow morning (the owner), not here.
- Cargo.toml 0.2.0; CHANGELOG `16 ธันวาคม 2569 · รุ่น 0.2.0` (Thai and English): the two certificates, ATTACH,
  fair turns, sturdier, more MySQL, fixes, server::running, ARM64. The site: four news items, the release fallback
  0.2.0, sqllogictest "last run 16 December"; packaging readmes start with "ฐานข้อมูลไผ่ · Phai SQL ... รุ่น 0.2.0".
- packaging/linux/make.sh takes the processor: none or `x86_64`, or `aarch64`; anything else refused. Each stages
  in dist/linux-<arch>/ (the old dist/linux/ of 0.1.0 is left). site/build.py puts `linux_arm64` in release.json when
  the file is there; the download page has its card and /download/linux-arm64 (counted as the others); the Linux
  install text says how to choose (`uname -m`) and that every file is static, for any Linux.
- Made (none is committed; dist/ is not in git):
  - dist/phai-sql-preview-windows/phai-sql-server.exe, 7,399,424 bytes; `--version` says 0.2.0.
  - dist/phai-sql-0.2.0-linux-x86_64.tar.gz, 3,194,531 bytes, sha256 136dd70f...49ac6d2f: unpacked and run on the
    VPS (Ubuntu 24.04): `--version` 0.2.0, SHA256SUMS OK, then removed from it.
  - dist/phai-sql-0.2.0-linux-aarch64.tar.gz, 2,978,316 bytes, sha256 e988b064...9aade0: an AArch64 ELF (machine 183),
    static; **not run** (no ARM machine here).
- Not done: the site built and uploaded (the owner's word), the speed measured (tomorrow morning). No engine code
  changed, so no test suite was run for this; sqllogictest was run on this code earlier today (622/622).

## 2026-12-16: 0.2.0 on phai-sql.monrak.net (phai-sql's session, the owner: "Upload both")

- `bash site/deploy.sh`: the site, the guide and three downloads. Checked live: / answers 200 and says 0.2.0,
  aarch64 and `uname -m`; /download/server, /download/linux, /download/linux-arm64 answer 302 to files/; each file
  downloaded from files/ has the size and SHA-256 made here (zip c0bbb864..., x86_64 136dd70f..., aarch64 e988b064...).
- Found while checking at 375 px: the header still said "Phai SQL" alone (the names decision of 2026-12-10 puts the
  Thai name first). Now ฐานข้อมูลไผ่ with PHAI SQL under it, and the page titles start "ฐานข้อมูลไผ่ · Phai SQL";
  site.css under 520 px hides the header's GitHub link (it is in the hero too) so name and Download sit side by side.
  index.php and site.css uploaded alone; seen at 375 px in Thai and English.

## 2026-12-16: a PRAGMA with no columns answers OK through the server (Studio's session, sub-agent: for PHS's board)

`PRAGMA foreign_keys = ON` through phai-sql's MySQL server was sent as a result set of 0 columns
(`Session::rows`, the "not a SELECT" branch in src/server/session.rs): its first packet, the
count 0, is what an OK starts with, so the client took it for an OK and read the EOF/OK after it
as the next statement's answer. MySQL's own client said "Malformed packet"; phai-data's waited, so
PHS's board (Phai Studio's site under PHS, which sends `PRAGMA foreign_keys = ON` before its
`CREATE TABLE IF NOT EXISTS topics`) answered 503 after 30 s. Now a statement whose result has no
columns answers MySQL's OK. Test: tests/server.rs `a_pragma_without_rows_then_more` (fails as
"Malformed packet" before, passes after); the whole of tests/server.rs passes (14, 12 s). phs-db's
tests/pdo_board.rs (in phai-phs) runs the board's statements in order.

## 2026-12-17: Phai License 1.0 (Studio's session, sub-agent)

phai-sql is under the one Phai License 1.0 (ใบอนุญาตไผ่ 1.0): `LICENSE` is a copy of phai-studio's
`LICENSES/Phai-License-1.0.md` (Studio's garden check says when it is not), Cargo.toml takes `license-file`, the MIT
text is `LICENSES/MIT.txt` for releases up to 0.1.0 preview 2, NOTICE says so and lists Tabler Icons (MIT). The server's
`@@license` says `Phai License 1.0`. README, the website and the blueprint say the new licence.

## 2026-12-17: the engine under Phai Browser's storage (phai-browser's ช4 session)

Phai Browser's IndexedDB, Web Storage, client storage registry, HTTP disk cache and cookie jar now run on phai-sql
(phai-browser crates/phai-rusqlite: rusqlite's API on phai-sql). What that needed here:
- A `server` feature (default on): the MySQL server (src/server, the phai-sql-server program) and what only it
  uses (rsa, sha1, rustls, rustls-rustcrypto) are optional, so the browser takes `default-features = false` and
  carries no server, TLS or RSA. Cargo.toml's half of this went in with the licence commit 0e79593 (the licence
  session committed the file while this was being made); lib.rs's `cfg(feature = "server")` is in this commit.
  Without the server some helpers only it calls are dead code: allowed in that build only.
- `PRAGMA synchronous`, `mmap_size`, `journal_size_limit` were refused ("a later stage"); Servo sets all three on
  every file it opens. Now taken: synchronous answers 2 whatever is asked (phai-sql syncs every commit in full),
  mmap_size 0 (it never maps the file), journal_size_limit kept and reported (-1 by default). tests/program_pragmas.rs.
- Tried from the browser's side: every SQLite file of a real browser profile (65 files, UTF-16, 8 with a WAL) opens
  and passes integrity_check; WPT IndexedDB on phai-sql 903 subtests against SQLite's 893.
- Whole suite run once (debug): every test file, 0 failed (460 tests counted).

## 2026-12-18: Cargo.toml [profile.dev] debug = "line-tables-only" (Phai Studio's session)

กติกาของ Studio (phai-studio docs/decisions.md 2026-12-18, เจ้านายสั่ง "ทำเลย"): build แบบ debug เก็บเลขบรรทัด ไม่เก็บตัวแปรทุกตัว target เล็กลงราวครึ่ง
F5 ใน Studio ยัง build โปรแกรมที่รันพร้อมตัวแปร; ต้องการตัวแปรใน debugger อื่น: `cargo build --config 'profile.dev.package."NAME".debug="full"'`
เปลี่ยน profile แล้ว build ครั้งถัดไป compile ใหม่ทั้งหมดครั้งเดียว; ของเก่า Studio กวาดเองหลังหนึ่งวัน (phai-studio check)


## 2026-12-18: Phai OS in the site's ตระกูลไผ่ (phai-os's session)

The owner: "ใส่ Phai OS ในแถบตระกูลไผ่ของเว็บอื่นด้วย จัดไปเลย". A card for ระบบปฏิบัติการไผ่ · Phai OS
(https://phai-os.monrak.net/, its new site) before Phai ERP in the Thai and English family lists of site/index.php
(with assets/family/phai-os.svg, monrak-site's logo, where the cards carry logos). Put up by replacing only the live
index.php (the live file had the card added the same way, so nothing else of this repository went up with it) and the
logo; checked live, Thai and English.

On phai-sql: site/index.php here is ahead of the live one (the Phai License text, committed and not yet put up); that stays for this repository's own deploy.

## 2026-12-18: Phai License 1.1 (Studio's session)

The owner changed point 2 of the one licence (Phai Studio's `LICENSES/Phai-License-1.1.md`): the source is open to read
and to learn from; changing phai-sql and compiling or giving out the changed version needs a licence Kirati Kittikhun
signs; Phai's own releases may be passed on free, unchanged. `LICENSE` is now a copy of 1.1; NOTICE says 1.1 from
2026-12-18 and that what came out under 1.0 (2026-12-17 to 2026-12-18) keeps it; README, the website (site/index.php,
not yet put up), the blueprint and AGENTS.md say the new rights. The server's `@@license` is `LICENSE_NAME`
("Phai License 1.1") in src/server/session.rs, and a new unit test (`license_variable_names_the_licence_in_license`)
checks it against LICENSE's first line, so the two cannot drift again. The decision is in docs/decisions.md.
Tests: `cargo test -p phai-sql --lib server::session`: 4 passed, 0 failed (the new one among them).

## 2026-12-18: phai-sql.monrak.net on PHS (phai-sql's session)

The owner: "ต้องเป็น .phs เท่านั้น", and for this site "ฝากเว็บ Studio กับ SQL ย้ายไป .phs ด้วย", put up as part of the move.
The site is no longer PHP and static .html: `site/` is a site of ภาษาไผ่ · PHS (`Cargo.toml`, `phai-sql-website.phj`), run by
phs serve on the VPS, as phai-os.monrak.net and phai-phs.monrak.net are. The Phai License 1.1 text, committed and not
yet put up before, went up with it.

- **Pages.** `pages/index.phs`: the home page, Thai and English in one file by PHS's `?lang=en` (and its cookie); the words
  and numbers lifted from index.php into `src/site.rs` (as data: FEAT, NEWS, SEC, PROOF, SPEED, FAMILY, MORE), the release in
  `src/release.rs`. The lessons: `build.py` writes docs/learn/{th,en}/X.html as `pages/learn/{th,en}/X.phs` (74 pages, git
  ignores them: docs/learn stays the one source), every link made absolute without .html (`/learn/th/03-where`), its
  learn.css/js/mark.svg and src/practice.sql into `public/learn/`. Lessons keep /learn/th and /learn/en as paths (each
  page is in one language, as the guide is built); `/learn` sends to the visitor's language.
- **What the PHP kept on the server, carried over.** storage/counts.json (downloads 42, visitors 103) is now
  `/var/lib/phs/data/phai-sql-website/counts.json`, written by `site.rs` `count()` whole and renamed, under a mutex and a
  lock file (the old and new version run together for a moment at a swap), a file that does not read as counts left as
  it is (tests). `/download/server`, `/download/linux`, `/download/linux-arm64`: 302 to `/files/...`, counted on GET.
  `/seen`: one visitor a year per browser, never a bot (the PHP's User-Agent list); a GET from the page's script (the PHP
  took sendBeacon's POST; a POST to PHS needs the CSRF token). release.json became `src/release.rs`; `build.py --release`
  makes a new release from dist/ as the old build.py did. The files on offer (`public/files/`, 15 MB, the 0.1.0 ones kept
  so their addresses still answer) are not in git: they were copied from the server, and build.py checks them against
  `release.rs`'s SHA-256 before every pack.
- **Old addresses.** `pages/[...rest].rs` answers 301: `/learn/th/X.html` → `/learn/th/X`, `/learn/{th,en}/index.html` →
  `/learn/{th,en}`, `/learn/index.html` → `/learn`, `/index.php` and `/index.html` → `/`, the query kept
  (`/index.php?lang=en` → `/?lang=en`); phs itself sends `/learn/th/` to `/learn/th` (308). The PHP's `?lang=en` is PHS's.
  phai-dbstudio's links to `/learn/th/index.html` land on `/learn/th`.
- **Changed on purpose.** Phai Suite is out of the family cards (ended 2026-12-18; its logo gone); PHS's signature line is
  under every page; the icon CSS names only the woff2 it ships. Not kept: the PHP's choosing English from the browser's
  Accept-Language and its own `lang` cookie (PHS's rule for every Phai site: Thai unless `?lang=en` or `phs_lang`).
- **The server.** `/etc/phs/sites/phai-sql-website.toml` (listen 127.0.0.1:9104, fastcgi false, trust_proxy 127.0.0.1),
  `/etc/phs/keys/phai-sql-website.pub`; the signing key's private half is `~/.phs/phai-sql-website.key` on this computer,
  never on a server. aaPanel: the rewrite file emptied (its `location /` to index.php would clash with the proxy), its own
  CreateProxy (`/` → `http://127.0.0.1:9104`, which also turned PHP off: `enable-php-00`), and in the proxy file three
  lines of ours: `proxy_cache off`, `proxy_set_header X-Forwarded-Proto $scheme`, `expires 1m` commented out. Saving the
  proxy in aaPanel's panel writes that file again without them. The PHP's vhost, rewrite file and storage/, release.json,
  index.php are backed up in `/home/ubuntu/backups/phai-sql-php-20261218/`.
- **Found and fixed on the way.** aaPanel's global `proxy_cache cache_one` makes nginx send a HEAD to the site as a GET: my
  checks with `curl -I` were counted as downloads (42 → 52); the site's proxy now has `proxy_cache off` (phs answers its
  files itself, a year's cache for `?v=` addresses) and HEAD is HEAD again (checked: three HEADs, the count unchanged); the
  counts were put back to the PHP's last true numbers (42 and 103: the 3 GETs of my first crawl, at 21:55, taken out too).
  phai-os.monrak.net and phai-phs.monrak.net sit behind the same global setting and no X-Forwarded-Proto: told to their
  sessions through the shared notes, not changed here.
- **deploy.sh** (`sh site/deploy.sh`): phai-sql (site/, docs/learn, LICENSE), phai-phs, phai-os's crates and phai-studio's
  crates and apps at their last commits (git archive into a scratch folder), builds that phs, `build.py`, `phs pack
  --target x86_64-unknown-linux-musl --sign`, `sudo phs put phai-sql-website --wait 120`. First run 4 min 23 s: build
  66646768314d (phai-sql 98c0c94, phai-phs 0decc05, phai-os 1baa9f0, phai-studio 224ef91), 21.1 MB.
  Second run 3 min 25 s: build 589cf42da84b (phai-sql 01fdafd, the icon font), phs serve checked all 75 pages before
  the swap; the counts unchanged by it.
- **Checked.** Local (`phs dev`): every page, both languages; the text of /, /?lang=en and three lessons the same as the
  live PHP site's, line by line, but the licence, Phai Suite and the signature. Live from outside with curl, 120
  addresses (the PHP site's crawl: 106, and the unlinked old forms): 29 answer 200, 78 answer 301 and then 200, the
  downloads 302 then 200, `/learn` 303, trailing slashes 308; 404 only for what was never there or is gone
  (`/release.json`, `/nope`, the Suite logo, the two font fallbacks, the latter fixed after). Every response carries phs's
  Server-Timing; HSTS from phs. A crawl of the new site: 100 addresses, none with .html. In the browser at 375 px, Thai and
  English: no button on two lines, no broken picture, nothing wider than the screen; the lessons' menu and copy buttons
  run (their scripts carry PHS's nonce).
- **Tests.** `cargo test` in site/: 4 passed (counts as the PHP wrote them, counting under the lock with a broken file
  left alone, old addresses, numbers). `phs audit`: passed. Studio's check of the garden: nothing about phai-sql.
- **The PHP's files deleted** (the owner, 2026-12-18: "ลบได้ทั้งสองเว็บ"; done by phai-os's session): everything in
  /www/wwwroot/phai-sql.monrak.net but aaPanel's own (`.user.ini`, `.htaccess`, `.well-known`, `404.html`, `502.html`);
  /, /learn/th, robots.txt and ?lang=en checked live after. The backup in /home/ubuntu/backups/phai-sql-php-20261218/
  is kept. Still as before: the lessons' prev/next links wrap to two lines at 375 px, as
  they did on the PHP site (the guide's own look, cards rather than buttons).

## 2026-12-21: phai-sql dual, the Phai License 1.1 or GPL-2.0-only (phai-os's session)

Phai OS went GPL-2.0-only (phai-os docs/decisions.md 2026-12-21) and compiles phai-sql in (phai-roles, phai-data under the Server's
dashboard). Cargo.toml says `license = "LicenseRef-Phai-1.1 OR GPL-2.0-only"`, LICENSES/GPL-2.0-only.txt holds the FSF text, NOTICE
grants it and keeps the name. LICENSE stays the Phai License 1.1 (and `@@license` with it). AGENTS.md's licence section has the
exception, as D:\Project.Rust\CLAUDE.md.

## 2026-12-21: phai-sql dual, the Phai License 1.1 or GPL-2.0-or-later (phai-os's session)

Phai OS moved from GPL-2.0-only to GPL-2.0-or-later (the owner's approval, 2026-12-21: phai-display's `gpu` build takes
Apache-2.0-only crates, which GPLv3 can take and GPLv2 cannot). phai-sql's second choice follows: Cargo.toml
`license = "LicenseRef-Phai-1.1 OR GPL-2.0-or-later"`, NOTICE's licence lines, AGENTS.md's licence section. Phai OS
carries a copy of phai-sql in its `vendor/` (tools/vendor-sync.sh there), copied again from this repository's HEAD.

## 2026-12-25: Phai License 1.2 (Studio's session)

The owner ("ปิดไว้ แก้ใบอนุญาตเป็น 1.2 เลย"): point 2 of the one licence (Phai Studio's `LICENSES/Phai-License-1.2.md`) now
says the source Phai publishes, or gives with a program, may be read and learnt from, and Phai chooses which parts are
published. The rest is as 1.1. LICENSE is the new text and the lines that name it say 1.2; what came out before keeps
the licence it came with. Not pushed.

## 2026-12-27: the VPS's address, user and key name out of the repository (Studio's session)

- The VPS is the ssh Host `phai-vps`, set in `~/.ssh/config` on the owner's machine (HostName, User, IdentityFile). site/deploy.sh uses it: a new machine sets it first.
- Do not write the address, the key's name or the user folder back in. Older commits still hold them.
