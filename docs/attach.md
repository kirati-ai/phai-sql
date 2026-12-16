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
   - INSERT, UPDATE and DELETE, written `aux.t` or found without the name, beside a main or
     TEMP table of the same name; INSERT ... SELECT reading main and writing the attached file;
   - CREATE and DROP of TABLE and INDEX (WITHOUT ROWID, AUTOINCREMENT and its sqlite_sequence,
     CREATE TABLE ... AS), ALTER TABLE (ADD, RENAME TO, RENAME COLUMN, DROP COLUMN), REINDEX of
     a named index or table; SQLite's words for an object the file doesn't have;
   - the transaction: COMMIT, ROLLBACK, a failed statement undone, SAVEPOINT and ROLLBACK TO
     (each attached file's pages kept with the savepoint); the attached file's own write lock,
     held to the end of the transaction, so another program waits for it; DETACH of a file the
     transaction wrote: "database aux is locked";
   - `PRAGMA aux.x` for the pragmas that read a file (table_info, table_xinfo, index_list,
     index_info, index_xinfo, foreign_key_list, integrity_check, quick_check, page_count,
     page_size, user_version, application_id, schema_version, freelist_count, journal_mode,
     table_list), asked of that file; `PRAGMA temp.x` and `PRAGMA main.x` too; integrity_check
     and quick_check without a name check every database, as SQLite's do;
   - `main.t` in a change means main's table when a TEMP `t` hides it, and `temp.t` the TEMP
     one only ("no such table: temp.t" when there is none);
   - views and triggers of an attached file: read, made and dropped there, fired by its writes,
     INSTEAD OF triggers on its views. A view or trigger of main or of an attached file finds
     the names in it in its own database alone (SQLite's DbFixer: a main view reads main's `t`
     even beside a TEMP `t`), and may not name another database's objects ("view v cannot
     reference objects in database main"); a TEMP one finds names as anywhere.

   One transaction changes main (with temp), or one attached file (with temp). A change in a
   second file is refused clearly ("a transaction that changes more than one file ... a later
   stage"), before anything is written to it, until phase 3.

   Still refused clearly, for the rest of this phase:
   - a TEMP trigger on an attached file's table (`CREATE TEMP TRIGGER ... ON aux.t`): the TEMP
     schema's row would have to keep which database its table is in;
   - an attached file's foreign keys while they are enforced (PRAGMA foreign_keys = ON);
   - ANALYZE of an attached file, and ANALYZE with no name while files are attached (every
     database at once); REINDEX with no name (or a collation's) when an attached file has
     indexes: both would change more than one file;
   - `PRAGMA aux.x = v` and the pragmas not listed above.

   While a file is attached, no SELECT or DML plan is kept: another program may change that
   file's schema, which the main file's cookie doesn't show. Keeping them again, each with the
   cookies of the files it read, is the speed work left in this phase.
3. A transaction across several files:
   - Rollback journal: the super-journal, as SQLite writes it. All files commit, or none do,
     after a crash too. The crash test cuts power at every write.
   - WAL: each file commits on its own, as SQLite does there.
4. `ATTACH ... KEY` for an encrypted file (SQLCipher's own form), and VACUUM INTO an attached
   file.

What phai-sql cannot do yet keeps its clear refusal. Nothing is done differently without a word.
