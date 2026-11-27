# How phai-database can be as fast as SQLite (research, 2026-11-27)

> **Status, the same evening:** all fourteen changes are in. Measured since, as ratios to
> SQLite's time:
> - lookups 0.3–0.5×, count(\*) 0.4×, the index range count 1.0×, filter 1.0×, sort 1.2×
> - inserts 1.2–1.4×, deletes 0.8–1.2×, updates 1.3–2.1×
> - the file 5.9 MB against SQLite's 5.7 MB
>
> Two things went in that this research did not list: WHERE terms checked on the stored record
> before a row is filled, and count(\*) counting index entries in a range. HANDOFF.md has the
> table and what is still slower.

Two measured studies, one of reads and one of writes. Each was run in its own copy of the
repository with experiments switched on and off. A third source is what SQLite's own
documentation says it does for speed.

No kernel profiler was available: xperf and WPR need admin. Instead:
- Timers in the code.
- Counting allocators.
- A small sampling profiler of our own (a thread that pauses the main one every 100 µs and asks
  dbghelp where it is).
- A/B runs, with one change switched on and off in the same process.

This laptop (Core Ultra 7 155H, fast and slow cores) varies by about 2× between runs. So only
these numbers are trusted:
- ratios from interleaved runs,
- runs pinned to one core,
- the minimum of several runs.

**In short:** nothing here needs a new design. The gap is many small costs, and each has a
known fix:
- **Allocations.** About 130 per lookup, 48 per inserted row.
- **Parsing and planning on every statement.** That is about 70% of a lookup.
- **A row cursor that builds an object for every row.**
- **A `count(*)` that walks pages backwards.**
- **A fill rule that leaves pages a third empty after updates.**

The experiments already brought filter, sum/avg and top-10 sort level with SQLite, `count(*)`
to 0.2–0.5× (faster), and inserts from 2.4× to 1.6×.

## Where the time goes

### Reads (1M rows, `bench_db`)

| Query | Before (ratio to SQLite) | Cause, measured | After the experiments |
|---|---|---|---|
| count(\*) | 2.0× | **All I/O.** Counting with every page cached costs 0.34 ms for both engines. We count the table (10,227 pages) where SQLite counts the smaller index (5,618). `count_entries` also walks children right to left, so read-ahead never starts and every page is its own 4 KB read. | **0.2–0.5×** |
| count of an index range | 2.6–4× | 90 ns an entry against 30: `str::from_utf8` on every key comparison (11%), an Entry and an Rc per entry (20%), cursor stepping. SQLite compares string keys with memcmp. | 2.2× |
| sum/avg, filter, top-10 sort | 1.4×, 1.8×, 1.8× | **CPU, not I/O** (our read-ahead is already cheaper than SQLite's 4 KB reads). 85 ns a row against 35: about 40% in the B-tree cursor (a `leaf_entry`/Entry and an Rc clone per row); varint reads not inlined (7 a row, 11–13%); record decoding about 25%. The filter goes through four layers to compare (`eval` → `binary` → `eval_cow` → `conv_cow` → `compare`). The sort builds a new key Vec per row (28%). | **1.0–1.1×** |
| point lookup | 2× in exclusive locking | 9–12 µs against SQLite's 2.5–3 µs: parse 1.7 µs, compile 5 µs, run 1.2 µs, **about 130 heap allocations** (64% of the time is in ntdll's heap). Compile clones the Table and every Index. | about 2–3 µs with a kept plan |

### Writes (100k rows, one index, `bench_write`)

| Operation | Before | Cause, measured | After the experiments |
|---|---|---|---|
| insert | 2.4× | Per row: index insert 3.8 µs (locate 2.0, encoding the entry 1.0), table insert 1.1 µs, encoding the record 1.0 µs, preparing values 0.46 µs, the statement prelude 0.43 µs. **47.7 allocations a row**; one varint encode allocated a Vec. | **1.6×** |
| update | 2.1× (WAL 3.3×) | The WHERE scan collects rows into a Vec, then reads each row again; 29% of rows fall to a full page rebuild; `delete_in_place` copied **two whole pages per row**. 72 allocations a row. | **1.7×** |
| delete | 1.1× | The same picking and page copies; the commit (journal + sync) is a third. | **1.0×** |
| WAL commit | about 15 ms slower | frames + sync 27 ms, then the autocheckpoint 23–30 ms | not looked into yet |

**File size** (7.3 MB against 5.7 MB):
- After the inserts, table leaves are 99.7% full on both sides. The difference is SQLite storing
  whole-number REALs as integers.
- The UPDATE is the real cause. Rows grow by one byte, full leaves split, and our "add a page
  above two thirds" rule turns three full siblings into five pages at 60%. Table leaves went from
  778 pages to 1,166; SQLite's went from 742 to 845.

## What to change, ranked by time saved

| # | Change | Where | Measured or estimated gain | Risk |
|---|---|---|---|---|
| 1 | **An allocation diet for writes**: varints written into the buffer, `record::encode_with` from `&Value` into one buffer, entries and keys without clones or `to_vec` | varint.rs, record.rs, write.rs, dml.rs | **measured: insert 573 → 366 ms**; allocations a row 48 → 13 (insert), 72 → 29 (update) | low: output byte for byte the same, tests pass |
| 2 | **Kept plans (prepared statements)**, by SQL text and schema cookie; also a `prepare()` API so callers pass values without text | database.rs `query_each`, dml.rs `execute` | **measured: lookups about 10 → 2–3 µs**; estimated −40 ms on 100k inserts | low; the plan is thrown away when the schema cookie moves |
| 3 | **A borrowed row cursor**: `Scan::next_row()` gives `(rowid, &[u8])` with no Entry or Rc; overflow into a buffer the Scan keeps | btree.rs, exec.rs `join` | **measured: sum/avg −20%, filter −21%, count(price) −22%** | low |
| 4 | **count(\*) from the smallest covering index, children walked left to right** | exec.rs, btree.rs `count_entries` | **measured: 31 → 7.5 ms** (SQLite 16) | none |
| 5 | **Sort keys in one reused buffer**, copied only for rows that stay in the top N | exec.rs `run_core` | top-10 sort from 2.0× to 1.0× (cumulative) | low |
| 6 | **A one-byte varint fast path, inlined** (as SQLite's getVarint32) and **text keys compared as bytes** (no `from_utf8`) | varint.rs, exec.rs `compare_raw` | measured 5–10% on every scan, about 10% on range counts | low. Invalid UTF-8 then sorts by bytes, as in SQLite. |
| 7 | **Leaf edits in place**: take a freeblock, or defragment the page where it is (SQLite's allocateSpace and defragmentPage) instead of rebuilding it | write.rs `insert_in_place`, `delete_in_place` | measured: page rebuilds on update 2,883 → 389; update −15 to −35 ms | medium: `free_space` must check everything before it changes anything |
| 8 | **The fill rule**: add a page above two thirds only in indexes, at 90% | write.rs `balance` | **file 7.28 → 5.98 MB at no cost in time**; SQLite's size needs a cheaper balance (#11) | low |
| 9 | **UPDATE/DELETE along one cursor**: no Vec of picked rows, no second read, delete at the cursor | dml.rs `pick`, `update`, `delete` | estimated −20 to −30 ms each | medium |
| 10 | **Fewer allocations when planning**: `Rc<Table>`/indexes borrowed from the schema, an arena for plan nodes (what SQLite's lookaside allocator is for: 10–15% by its own measure) | exec.rs Compiler | estimated 3–5 µs per statement not yet kept | low |
| 11 | **`balance_quick`** for appends at the right edge, and a cheaper balance (20–30 µs now) | write.rs | −10 ms now; makes a fuller fill affordable | medium |
| 12 | **Comparison nodes made for `column op literal`**, with the affinity applied to the literal once, at compile time | exec.rs | estimated −15 to −25 ms on the filter | low |
| 13 | **An append hint**: a new largest rowid goes down the right edge without a search | write.rs | estimated −25 ms on inserts | low |
| 14 | **Whole-number REALs stored as integers** in REAL columns, as SQLite documents | record.rs, dml.rs | 36 fewer pages in the bench | low |

Done together, #1–#8 are estimated to bring:
- reads level with SQLite (the range count at about 1.5×),
- inserts to about 1.2–1.4×, updates to about 1.3×, deletes to about 1×,
- the file to within 5% of SQLite's.

## What SQLite's documentation says it does

- **Prepared statements** (sqlite.org/opcode.html): SQL is compiled once into bytecode; running
  it again does no parsing or planning. Our #2.
- **Columns read only as far as needed** (opcode.html): a blob's content isn't loaded when only
  its length or type is asked for; a seek does no I/O until the cursor is read. Index comparisons
  use an unpacked key, without the rowid.
- **The lookaside allocator** (sqlite.org/malloc.html): each connection keeps slots of 128 and
  1,200 bytes, handed out from a free list with no search and no lock. It measures "as high as
  10% to 15%" faster. Our #1 and #10 aim at the same allocations.
- **Memory-mapped I/O** (sqlite.org/mmap.html): off by default (`mmap_size = 0`). Pages are then
  not copied from the kernel, which helps queries. On Windows a file in use can't be shrunk, and
  an I/O error becomes a signal the program can't catch. Not recommended for us as a default.
- **How SQLite measures** (sqlite.org/cpu.html): CPU cycles counted with cachegrind over about
  30,000 statements, repeatable to 7 digits. Cycles fell to 29% of their 2008 count, mostly from
  2013 to 2017, through micro-optimizations of 0.05–0.1% each. Steady small changes, measured
  exactly, is the method.

## The benchmarks themselves

- **SQLite gets a prepared statement in `bench_write`; we get SQL text.** Given text each time,
  SQLite's insert loop takes 564 ms instead of 273. Once #2 is done, compare prepared with
  prepared.
- **Settings:** both sides use synchronous = FULL, the same journal mode, and every timing
  includes its commit.
- **Caches differ:** SQLite has 2 MB, we have 8 MB. Neither holds the 42 MB table. A column with
  SQLite in mmap or with a large cache would show SQLite at its best.
- **count(\*) compares different plans:** SQLite counts the index, we counted the table. #4
  fixes this.
- **Best of 3 is too few here.** Same-binary runs varied by 20–80%. Use at least 7 runs,
  SQLite and ours interleaved, pinned to one core.

## Where the experiments are

They are not committed. They are in the two research worktrees, marked `EXPERIMENT`, with
switches to turn each one off:
- **Reads:** `.claude/worktrees/agent-a5b72402e6d61e1ea`. Probes in `examples/probe.rs`; the
  sampling profiler in `examples/sprof.rs` (needs dbghelp.dll beside the exe and
  `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`).
- **Writes:** `.claude/worktrees/agent-a2c6810e0830492d6`. Phase timers in `src/prof.rs`;
  benches in `examples/bench_phases.rs`, `bench_write_fast.rs`, `fair_sqlite.rs` and
  `fill_stages.rs`.

They are a guide, not code to merge as it is. Each change goes in on its own, with the full test
suite and the crash test run each time.
