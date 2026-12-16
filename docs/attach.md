# ATTACH: several files under one connection

SQLite's `ATTACH DATABASE file AS name` puts another database file beside `main` and `temp`. Every
table is found by `name.table`, or without a name in the order temp, main, then the attached ones
in the order they came. The limit is 10 attached files (SQLITE_LIMIT_ATTACHED). phai-sql refused
ATTACH and DETACH until now (`Error::Unsupported`); this is the plan, in phases, each matching
SQLite 3.54.1 (attach.c, read from SQLite's public-domain source) and tested against it.

## How it is built

- **A slot for each database.** 0 is main, 1 temp, 2 to 11 the attached ones, in the order they
  came (SQLite's `db->aDb[]`). Each table, index, view and trigger knows its slot (what `temp: bool`
  said for two). DETACH closes the gap, as `sqlite3CollapseDatabaseArray` does, and the slots after
  it are numbered again.
- **Each attached file is a whole `Database`** of its own: its own pager, locks, journal or WAL,
  schema and cache. The connection keeps them as `Rc<Database>` in its list.
- **A statement holds what it uses.** When a statement starts, it takes its own copy of the list
  (at most 10 `Rc`s). Its scans borrow the pagers from that copy. So a DETACH never frees a file a
  running statement still reads. The file is closed when the last copy goes, and nothing keeps
  growing however often files are attached and detached.
- **Names.** The parser keeps the schema name it reads (`aux.t`, `main.t`, `temp.t`) instead of
  dropping it. One function finds a table, index, view or trigger: by its slot when a name is
  given, else in the order temp, main, attached. `main.t` now means main's `t` even when a TEMP `t`
  exists (before, the TEMP one was found).
- **Locks and transactions.** A statement locks each file it reads or writes, as SQLite's
  OP_Transaction does for each database. COMMIT and ROLLBACK go to every file the transaction
  touched.

## Phases

1. ATTACH and DETACH:
   - the file, `':memory:'` and `''` (a new empty database in memory);
   - the limit of 10;
   - SQLite's errors: "too many attached databases - max 10", "database X is already in use",
     "unable to open database: F", "attached databases must use the same text encoding as main
     database", "no such database: X", "cannot detach database main", "database X is locked";
   - `PRAGMA database_list`;
   - reads with `aux.t` and without a name, `aux.t.c`, a join of `main.t` and `aux.t`;
   - `aux.sqlite_schema`;
   - a read lock on an attached file only once a statement uses it, held to the end of the
     transaction (DETACH: "database X is locked");
   - every change in an attached file, and a view of one, refused clearly ("a later stage");
   - writes naming a database that isn't attached answered with SQLite's words ("unknown
     database X", "no such table: X.t", DROP ... IF EXISTS doing nothing).

   While a file is attached, no SELECT or DML plan is kept: another program may change that
   file's schema, which the main file's cookie doesn't show.
2. Writes in an attached file:
   - INSERT, UPDATE and DELETE;
   - CREATE and DROP of TABLE, INDEX, VIEW and TRIGGER, and ALTER;
   - `PRAGMA aux.x` for the schema pragmas;
   - views and triggers of an attached file (their names found in their own file);
   - `main.t` naming main's table when a TEMP `t` exists, in changes too;
   - plans kept again, each with the cookies of the files it read.

   One transaction may change main and temp and one attached file. A transaction that changes
   two files or more is refused clearly ("a transaction that changes more than one file (a later
   stage)") until phase 3.
3. A transaction across several files:
   - Rollback journal: the super-journal, as SQLite writes it. All files commit, or none do,
     after a crash too. The crash test cuts power at every write.
   - WAL: each file commits on its own, as SQLite does there.
4. `ATTACH ... KEY` for an encrypted file (SQLCipher's own form), and VACUUM INTO an attached
   file.

What phai-sql cannot do yet keeps its clear refusal. Nothing is done differently without a word.
