# UPDATE's speed against SQLite: where it stands (2026-11-29)

For whoever carries on. Read HANDOFF.md's sections of 2026-11-29 evening first; this page is the
working notes behind them.

## Where it stands

UPDATE of 100,000 rows, a table `items(id INTEGER PRIMARY KEY, name TEXT, price REAL)` with an
index on `name`, WAL mode, in one transaction (`examples/sprof.rs --update`, best of 5, phai-sql
and SQLite alternating, on main at 4a14461):

| UPDATE | SQLite 3.54.1 | phai-sql | gap | at the start of the day |
|---|---:|---:|---:|---:|
| `price = price` (nothing changes) | ~21-27 ms | ~55-67 ms | ~2.1x | 7.2x |
| `price = price * 1.1` (a quarter of the rows grow: pages split) | ~21 ms | ~115-180 ms | ~3.9-5x | 27x |
| `name = name \|\| 'x'` on a tenth (the index changes) | ~39 ms | ~66 ms | ~1.8x | 2x |
| a table with the server's strict-mode CHECKs (`examples/check_update.rs`) | ~45 ms | ~340 ms | | ~300x |

Through the server against MySQL 8.0.27 (PHP mysqli, 100,000 rows): UPDATE every row 0.107 s
against MySQL's 0.960 s. Through the server phai-sql is ahead; embedded, SQLite still is.


**Update, 2026-11-29 night:** Gemini's branch (one-pass and page-at-a-time leaf engines, a flat
register VM for SET / WHERE / CHECK, batched index changes) is merged. check_update, side by side,
best of 5, twice: phai-sql 73-187 ms before, 22-65 ms after; SQLite 29-63 ms in the same runs. The
sprof table above is from before it and not measured again. See HANDOFF.md's sections of that night.

**This laptop varies up to twice between runs** (P- and E-cores). Compare only runs made side by
side, alternating, best of several; a ratio is worth more than a time.

## How UPDATE runs now

- `update_fast` (src/sql/dml.rs), taken for the usual UPDATE (no triggers, OR REPLACE, RETURNING,
  FROM, generated columns, foreign keys of or to the table, rowid set, indexes on expressions or
  partial, WITHOUT ROWID; see `fast_plan`). As SQLite runs it:
  1. pass 1 (`pick` through `select_each_ref`): the rows the WHERE takes, with their new values, kept
     in a flat `RowList` (spills to a temp file past temp_memory);
  2. pass 2, each row: found on the leaf the last one was on (`write::Hint`, guarded by the pager's
     `shape` counter), its record made from the old one with the columns not set copied as bytes
     (`record::splice_cell`, what to do per column decided once: `record::Splice`), NOT NULL /
     STRICT / CHECK only for the columns set (CHECKs compiled once, columns as parameters:
     `check_with_params`), UNIQUE and index changes only for indexes holding a column set, the
     cell written over in place when its size stays (`overwrite_hinted`).
- Everything else: the old loop in `update`, also faster (indexes not set left alone, old values
  moved, no foreign-key search on a table without any).
- The executor lends rows (`run_core_ref` / `run_select_ref` in src/sql/exec.rs): a plain SELECT
  core works each row into one reused vector.

## Where the time goes now (sprof profiles)

`price = price` (no page changes shape): no single part dominates. Roughly: update_fast's own work
~14%, splice_cell ~12%, the pager's page lookups (clean_page, page) ~10%, pass 1 in the executor
(run_core_ref, join_at, eval, Scan) ~15%, varint reads ~5%, the rest small. Heap work is gone
(it was ~25% before the executor change).

`price = price * 1.1` (1,357 balances in the statement; SQLite's file grows the same way, 550 to
641 pages in a plain test, so it splits too): balance ~16% (measuring every cell of the three
siblings, cut, the pages written), rows that grow and defragment their page, a full walk from the
root after each split (the hint is dropped when the shape changes), plus all of the above.

SQLite's own run is ~30% file I/O (its 2 MB cache spills to the WAL); its CPU work is ~20 ms.

## Tried, and what came of it

- **editPage-style balance** (branch `editpage-try`, commit 1cc19b5, local only): table leaves
  balanced from offsets and lengths read off the pages, each kept page edited in place (cells that
  stay not copied, free room written back as freeblocks and fragments, rebuildPage when they don't
  fit). Correct in update_paths, write, integrity, indexes, spill (not soaked, not fuzzed, not the
  whole suite). **No measured gain**: balance's share stayed ~16%; the sort of cells by offset that
  editPage needs replaced Tree::read's cost. Not merged.
- Timing parts of the loop with `Instant` in the hot path distorts the result (it cost more than
  some parts measured); sprof's sampling is the better tool.

## Ideas not tried yet, by expected gain

1. **Keep the hint across a balance**: after a split the next row walks from the root; balance
   knows which page now holds the next rowids (the right sibling).
2. **Fewer pager lookups per row**: `row_payload` and `overwrite_hinted` each look the page up;
   hold the leaf for the run of rows on it (careful: a held `Rc` makes `modify` copy the page).
3. **Pass 1 without the executor** when there is no WHERE (or a rowid range): walk the table's
   B-tree directly, collecting rowid and the new values.
4. **Defragmenting in place** when a grown row doesn't fit the gap (`insert_in_place` step 4 copies
   every cell of the page each time).
5. editPage without the sort: an occupancy bitmap of the page instead of sorting cell ranges.
6. The large one: a bytecode executor like SQLite's VDBE (registers reused, columns decoded only
   when read). Weeks; it changes every query.

## How to measure

Build sprof with line tables (needs `dbghelp.dll` beside the exe; Windows has one in System32):

```
set CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
cargo build --release --example sprof
copy C:\Windows\System32\dbghelp.dll target\release\examples\
target\release\examples\sprof.exe "UPDATE items SET price = price * 1.1" 20 2000 --update
target\release\examples\sprof.exe "UPDATE items SET price = price * 1.1" 20 2000 --update --sqlite
```

The side-by-side comparison used for every number above (bash; best of 5, alternating):

```bash
cd /d/Project.Rust/phai-sql
for q in "UPDATE items SET price = price" "UPDATE items SET price = price * 1.1"; do
  bp=99999; bs=99999
  for i in 1 2 3 4 5; do
    a=$(./target/release/examples/sprof.exe "$q" 3 2000 --update 2>&1 | head -1 | sed 's/.*(\([0-9.]*\) ms each.*/\1/')
    b=$(./target/release/examples/sprof.exe "$q" 3 2000 --update --sqlite 2>&1 | head -1 | sed 's/.*(\([0-9.]*\) ms each.*/\1/')
    bp=$(python -c "print(min($bp,$a))"); bs=$(python -c "print(min($bs,$b))")
  done
  echo "$q | phai $bp | sqlite $bs | ratio $(python -c "print(round($bp/$bs,2))")"
done
```

`examples/check_update.rs` measures a table with the server's CHECKs; tests/update_paths.rs holds
the correctness cases (every one against SQLite, files compared, integrity_check).

## Rules that still hold

Any change to src/file/write.rs, pager.rs, wal.rs or autovac.rs: the whole suite, sqllogictest
(622 of 622), and the 10-minute soak before committing (CLAUDE.md). Commit locally; push only when
the owner says so.
