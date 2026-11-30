# What Phai Database Studio needs from the phai-sql engine

What a Phai Database Studio feature needs from the phai-sql engine (`src/`, `tests/` at the repo
root) is written here: what dbstudio wants, why, and how far it got. On 2026-11-30 the engine was
held by another session (speed and reviews), so dbstudio left it alone; that work was merged and
pushed at 1128652, and the engine is free again.

## 1. A query's plan (Display Plan, as SSMS's) - in the engine (2026-11-30)

- **What**: `Database::query_plan(sql) -> Result<Vec<PlanStep { depth, detail }>>`, the plan
  the engine chose for a SELECT, a step a line with its depth: how each table is read (SCAN t;
  SEARCH t USING [COVERING] INDEX ix (a=? AND b>?); SEARCH t USING INTEGER PRIMARY KEY
  (rowid=?); LEFT-JOIN), subqueries, compounds, VALUES, and what is sorted (USE TEMP B-TREE FOR
  ORDER BY / GROUP BY / DISTINCT). Taken from the compiled plan's `Access` of each level
  (`describe` on `SelPlan` / `CorePlan` / `Level` in src/sql/exec.rs).
- **Why an API, not EXPLAIN QUERY PLAN**: SQLite's statement numbers its rows by its bytecode
  (`id`, `parent`), which this engine does not have; answering it differently would break the
  rule "what can't be done exactly as SQLite does is refused". The statement stays an error.
- **An AI's or a guest's connection**: the SELECT is checked by the private columns' rule
  (`guard::check_select`) first, as `query_each` checks it: what it may not run, it may not plan.
- **Tests**: tests/plan.rs (4). dbstudio's src/engine.rs `plan` uses it; the SQL tab's window
  test checks `SEARCH customer USING INTEGER PRIMARY KEY (rowid=?)` and a DELETE refused.
- **The patch** (engine-query-plan.patch) is gone: it had stopped applying only because the
  engine's files have CRLF line ends and the patch LF; the code it hooked into had not changed.
- **Not covered**: UPDATE / DELETE's plans (their WHERE uses the same access choice, through
  another path); subqueries inside expressions. The engine's fast paths for count(*) and
  aggregates over one table read the same rows the plan says (SCAN t), only faster.

## 2. A backup restored into an open file (Restore, as SSMS's) - not started

- **Wanted**: `Database::restore_from(&self, src: &Database) -> Result<()>` - the pages of `src`
  written over this database as one transaction (journaled, or into the WAL), as SQLite's
  `sqlite3_backup` does with an open database as its destination (the sqlite3 shell's
  `.restore`): other connections see the old database or the restored one, never a mix, and a
  crash leaves one or the other.
- **Why**: dbstudio's Restore (backup.rs) replaces the file itself, so it must refuse while any
  program has the file open, and between its check that no one has it and the rename there is a
  moment another program could open it. A restore through the pager has neither problem.
- **Until then**: dbstudio checks the backup (integrity_check), refuses a file that is open
  anywhere (opened alone with no sharing), keeps the file as it was beside it with its -wal,
  -shm, -journal and -keys, then copies the backup in. Back Up uses `Database::backup_to` as it is.
