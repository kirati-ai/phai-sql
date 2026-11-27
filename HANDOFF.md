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

| Query | SQLite ms | phai-database ms |
|---|---|---|
| look up by id | 0.07 | 0.01 (5× faster) |
| look up by an indexed name | 0.05 | 0.01 |
| first screen of 50 rows | 0.11 | 0.03 |
| jump to the middle (id range), 50 rows | 0.11 | 0.03 |
| count(*) | 14 | 25 (1.8×) |
| sum and avg over all rows | 77 | 118 (1.5×) |
| a filter without an index | 69 | 185 (2.7×) |
| GROUP BY month over all rows | 520 | 722 (1.4×) |
| a sort without an index, top 10 | 85 | 240 (2.8×) |

10,000,000 rows (a 1 GB-class file), after covering-index reads were added: an index that holds
every column a query reads is read without visiting the table.

| Query | SQLite ms | phai-database ms |
|---|---|---|
| look up by id | 0.17 | 0.03 (5× faster) |
| look up by an indexed name | 0.12 | 0.03 |
| first screen of 50 rows | 0.18 | 0.04 |
| jump to the middle (id range), 50 rows | 0.15 | 0.05 |
| count of names in an index range | 5.9 | 31.6 (5.4×) |
| count(*) | 171 | 361 (2.1×) |
| sum and avg over all rows | 937 | 1,442 (1.5×) |
| a filter without an index | 690 | 1,822 (2.6×) |
| GROUP BY month over all rows | 5,806 | 7,339 (1.3×) |
| a sort without an index, top 10 | 854 | 2,425 (2.8×) |

What a data grid needs (lookups, a screen, a jump) is faster than SQLite at both sizes.
**Everything is within the blueprint's 3× except the index-range count (5.4×).** Before covering
reads it was 143×. What's left: each entry's text is built as a String to be compared, where
SQLite compares the record's bytes. Comparing values in the record without building them is the
next step there. Peak memory has not been measured yet.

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
- sorts, groups and DISTINCT hold their rows in memory. The blueprint's spilling to disk
  (`temp_memory`) is still to come, before 10-million-row sorts are safe.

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

### Next

1. Spill sorts, groups and DISTINCT to disk past `temp_memory`, and measure peak memory at 10M
   and 100M rows.
2. sqllogictest (check its licence first), and the rest of stage 1's corpus and `cargo-fuzz`.
3. Then stage 3, writing: the B-tree insert and balance, the rollback journal, the crash test.

## Rules

- Commit locally; push only when the owner says so.
- No MySQL or MariaDB source code is ever read; the server is written from protocol documents.
- Cryptography only from RustCrypto, never our own.
- Every file the engine writes must pass SQLite's `PRAGMA integrity_check`.
