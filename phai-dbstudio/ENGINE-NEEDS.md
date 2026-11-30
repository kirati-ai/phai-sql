# What Phai Database Studio needs from the phai-sql engine

The engine (`src/`, `tests/` at the repo root) is being worked on by another session (speed, not
committed yet - the owner, 2026-11-30). Phai Database Studio's work leaves it alone: what a
dbstudio feature needs from the engine is written here, and dbstudio says "not supported yet"
for a phai-sql file until it is in. Each item: what dbstudio wants, why, and how far it got.

## 1. A query's plan (Display Plan, as SSMS's) - written, kept as a patch

- **Wanted**: the plan the engine chose for a SELECT, a step a line with its depth: how each
  table is read (SCAN t; SEARCH t USING [COVERING] INDEX ix (a=? AND b>?); SEARCH t USING
  INTEGER PRIMARY KEY (rowid=?); LEFT-JOIN), subqueries, compounds, VALUES, and what is sorted
  (USE TEMP B-TREE FOR ORDER BY / GROUP BY / DISTINCT).
- **Why an API, not EXPLAIN QUERY PLAN**: SQLite's statement numbers its rows by its bytecode
  (`id`, `parent`), which this engine does not have; answering it differently would break the
  rule "what can't be done exactly as SQLite does is refused". So the statement stays an error
  and the plan is `Database::query_plan(sql) -> Result<Vec<PlanStep { depth, detail }>>`.
- **Done**: `engine-query-plan.patch` (beside this file): `PlanStep` and `describe` for
  `SelPlan` / `CorePlan` / `Level` in src/sql/exec.rs (from the compiled plan's `Access` of each
  level), `Database::query_plan` in src/database.rs, `pub use sql::exec::PlanStep` in src/lib.rs,
  and tests/plan.rs (3 tests; they passed on 2150811). `git apply --check` passed on 2150811;
  after the speed work, check it again.
- **Then in dbstudio**: src/engine.rs `plan` becomes
  `Ok(self.0.query_plan(sql).map_err(|e| e.to_string())?.into_iter().map(|s| (s.depth, s.detail)).collect())`,
  and the SQL tab's window test (selftest `sql_tab`) checks
  `SEARCH customer USING INTEGER PRIMARY KEY (rowid=?)` instead of "not supported yet".
- **Not covered by the patch**: UPDATE / DELETE's plans (their WHERE uses the same access
  choice, through another path); subqueries inside expressions.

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
