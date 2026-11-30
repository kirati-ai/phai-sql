//! Review 4d, the data-changing statements: constraint-level ON CONFLICT clauses, UPSERT's
//! clauses and constraints in SQLite's order, AUTOINCREMENT's sqlite_sequence, the rowid set to
//! NULL, STRICT keys, RETURNING, UPDATE ... FROM, the outer OR clause in trigger bodies, RAISE
//! with an expression, changes() / total_changes() / last_insert_rowid(), and smaller items.

mod common;
use common::Pair;

/// Item 1: ON CONFLICT on a UNIQUE, PRIMARY KEY or NOT NULL constraint is how the constraint is
/// resolved when the statement names no OR clause (insert.c, OE_Default).
#[test]
fn constraint_level_on_conflict() {
    let p = Pair::new("r4d-onconf");
    p.run("PRAGMA foreign_keys=OFF");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b UNIQUE ON CONFLICT REPLACE); INSERT INTO t VALUES(1,1)");
    p.same("INSERT INTO t VALUES(2,1) RETURNING *");
    p.same("SELECT * FROM t");
    // The statement's own OR clause wins.
    p.run("INSERT OR ABORT INTO t VALUES(3,1)");
    p.run("INSERT OR IGNORE INTO t VALUES(3,1)");
    p.run("INSERT INTO t VALUES(5,5); UPDATE t SET b=5 WHERE a=2");
    p.same("SELECT * FROM t");
    p.run("CREATE TABLE u(a INTEGER PRIMARY KEY, b UNIQUE ON CONFLICT IGNORE); INSERT INTO u VALUES(1,1)");
    p.same("INSERT INTO u VALUES(2,1) RETURNING *");
    p.run("INSERT INTO u VALUES(3,1),(4,2)");
    p.run("UPDATE u SET b=2");
    p.same("SELECT * FROM u");
    p.run("CREATE TABLE i(a INTEGER PRIMARY KEY ON CONFLICT REPLACE, b); INSERT INTO i VALUES(1,1)");
    p.same("INSERT INTO i VALUES(1,2) RETURNING *");
    p.run("INSERT INTO i VALUES(2,2); UPDATE i SET a=1 WHERE a=2");
    p.same("SELECT * FROM i");
    p.run("CREATE TABLE n(a INTEGER PRIMARY KEY, b NOT NULL ON CONFLICT IGNORE)");
    p.same("INSERT INTO n VALUES(1,NULL) RETURNING *");
    p.run("INSERT INTO n VALUES(2,2); UPDATE n SET b=NULL");
    p.same("SELECT * FROM n");
    p.run("CREATE TABLE d(a INTEGER PRIMARY KEY, b NOT NULL ON CONFLICT REPLACE DEFAULT 9, c NOT NULL ON CONFLICT REPLACE, e NOT NULL ON CONFLICT REPLACE DEFAULT NULL)");
    p.same("INSERT INTO d VALUES(2,NULL,1,1) RETURNING *");
    p.run("INSERT INTO d VALUES(3,1,NULL,1)");
    p.run("INSERT INTO d VALUES(3,1,1,NULL)");
    p.run("UPDATE d SET b=NULL");
    p.same("SELECT * FROM d");
    // A table-level PRIMARY KEY or UNIQUE, a key that has its own index.
    p.run("CREATE TABLE k(a TEXT PRIMARY KEY ON CONFLICT REPLACE, b, c, UNIQUE(b, c) ON CONFLICT IGNORE); INSERT INTO k VALUES('x',1,1)");
    p.run("INSERT INTO k VALUES('x',2,2); INSERT INTO k VALUES('y',2,2); INSERT INTO k VALUES('z',2,3)");
    p.same("SELECT * FROM k ORDER BY a");
    p.run("CREATE TABLE k2(a, b, PRIMARY KEY(a) ON CONFLICT IGNORE); INSERT INTO k2 VALUES(1,1),(1,2),(2,2)");
    p.same("SELECT * FROM k2 ORDER BY a");
    // FAIL keeps the rows before; ROLLBACK ends the transaction.
    p.run("CREATE TABLE f(a INTEGER PRIMARY KEY, b UNIQUE ON CONFLICT FAIL); INSERT INTO f VALUES(1,1)");
    p.run("INSERT INTO f VALUES(2,2),(3,1),(4,4)");
    p.same("SELECT * FROM f");
    p.run("CREATE TABLE r(a INTEGER PRIMARY KEY, b NOT NULL ON CONFLICT ROLLBACK)");
    p.run("BEGIN; INSERT INTO r VALUES(1,1); INSERT INTO r VALUES(2,NULL)");
    p.run("COMMIT");
    p.same("SELECT * FROM r");
    // Several constraints broken: the index list's order (the newest first, REPLACE last).
    p.run("CREATE TABLE o(a UNIQUE, b UNIQUE ON CONFLICT REPLACE, c UNIQUE); INSERT INTO o VALUES(1,1,1)");
    p.run("INSERT INTO o VALUES(1,1,1)");
    p.run("INSERT INTO o VALUES(2,1,2)");
    p.same("SELECT * FROM o");
    p.run("CREATE TABLE o2(a UNIQUE, b UNIQUE); INSERT INTO o2 VALUES(1,1)");
    p.run("INSERT INTO o2 VALUES(1,1)");
    p.run("CREATE UNIQUE INDEX o2a ON o2(a); INSERT INTO o2 VALUES(1,1)");
    p.run("CREATE TABLE o3(a UNIQUE ON CONFLICT IGNORE, b UNIQUE ON CONFLICT REPLACE, c UNIQUE ON CONFLICT FAIL); INSERT INTO o3 VALUES(1,1,1)");
    p.run("INSERT INTO o3 VALUES(2,1,1)");
    p.run("INSERT INTO o3 VALUES(1,2,2)");
    p.same("SELECT * FROM o3");
    // INTEGER PRIMARY KEY REPLACE checked after the other constraints when theirs differ.
    p.run("CREATE TABLE ip(a INTEGER PRIMARY KEY ON CONFLICT REPLACE, b UNIQUE); INSERT INTO ip VALUES(1,1),(2,2)");
    p.run("INSERT INTO ip VALUES(1,2)");
    p.same("SELECT * FROM ip");
    // A WITHOUT ROWID key.
    p.run("CREATE TABLE w(a PRIMARY KEY ON CONFLICT REPLACE, b NOT NULL ON CONFLICT IGNORE) WITHOUT ROWID; INSERT INTO w VALUES(1,1)");
    p.run("INSERT INTO w VALUES(1,2); INSERT INTO w VALUES(2,NULL)");
    p.same("SELECT * FROM w");
    // Two clauses for one index.
    p.run("CREATE TABLE c1(a UNIQUE ON CONFLICT IGNORE, UNIQUE(a) ON CONFLICT REPLACE)");
    p.run("CREATE TABLE c2(a UNIQUE ON CONFLICT IGNORE, UNIQUE(a)); INSERT INTO c2 VALUES(1),(1)");
    p.run("CREATE TABLE c3(a PRIMARY KEY, UNIQUE(a) ON CONFLICT REPLACE); INSERT INTO c3 VALUES(1); INSERT INTO c3 VALUES(1)");
    p.same("SELECT count(*) FROM c2");
    p.finish();
}

/// Item 3: ON CONFLICT clauses matched to constraints by target in order, the constraints
/// checked in SQLite's order (insert.c: the clauses' indexes first, in their order).
#[test]
fn upsert_clauses_in_order() {
    let p = Pair::new("r4d-upsert");
    p.run("PRAGMA foreign_keys=OFF");
    let fresh = "DROP TABLE IF EXISTS t; CREATE TABLE t(a INTEGER PRIMARY KEY, b UNIQUE, c UNIQUE); INSERT INTO t VALUES(1,1,1),(2,2,2),(3,3,3)";
    p.run(fresh);
    p.run("INSERT INTO t VALUES(1,2,3) ON CONFLICT(c) DO UPDATE SET c=30 ON CONFLICT(b) DO UPDATE SET c=20 ON CONFLICT(a) DO UPDATE SET c=10");
    p.same("SELECT * FROM t");
    p.run(fresh);
    p.same("INSERT INTO t VALUES(1,2,3) ON CONFLICT(b) DO NOTHING RETURNING *");
    p.same("INSERT INTO t VALUES(9,2,3) ON CONFLICT(c) DO UPDATE SET b=22 RETURNING *");
    p.run(fresh);
    p.run("INSERT INTO t VALUES(1,2,3) ON CONFLICT(c) DO NOTHING ON CONFLICT DO UPDATE SET c=99");
    p.same("SELECT * FROM t");
    p.run("INSERT INTO t VALUES(1,5,6) ON CONFLICT(b) DO NOTHING ON CONFLICT(a) DO UPDATE SET c=excluded.c+100");
    p.same("SELECT * FROM t");
    p.run("INSERT INTO t VALUES(7,1,2) ON CONFLICT(a) DO NOTHING");
    p.run("INSERT INTO t VALUES(7,1,8) ON CONFLICT DO UPDATE SET c=-1");
    p.same("SELECT * FROM t");
    // A clause's DO UPDATE that breaks another constraint.
    p.run("INSERT INTO t VALUES(2,2,2) ON CONFLICT(a) DO UPDATE SET b=3");
    p.same("SELECT * FROM t");
    p.finish();
}

/// Item 4: sqlite_sequence only goes up, and starts from 0 (a negative rowid leaves it there).
#[test]
fn autoincrement_negative_rowid() {
    let p = Pair::new("r4d-autoinc");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY AUTOINCREMENT, b); INSERT INTO t VALUES(-10,1); INSERT INTO t(b) VALUES(2)");
    p.same("SELECT a, (SELECT seq FROM sqlite_sequence) FROM t");
    p.run("CREATE TABLE u(a INTEGER PRIMARY KEY AUTOINCREMENT, b); INSERT INTO u VALUES(-5,1)");
    p.same("SELECT * FROM sqlite_sequence ORDER BY name");
    p.run("INSERT INTO u VALUES(0,1); INSERT INTO u(b) VALUES(3)");
    p.same("SELECT * FROM u");
    p.same("SELECT * FROM sqlite_sequence ORDER BY name");
    p.finish();
}

/// Item 5 and 8: an INTEGER PRIMARY KEY set to NULL; a STRICT table's other PRIMARY KEY.
#[test]
fn null_keys() {
    let p = Pair::new("r4d-null-keys");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b); INSERT INTO t VALUES(1,1),(3,3)");
    p.run("UPDATE t SET a=NULL WHERE a=1");
    p.same("SELECT * FROM t");
    p.run("CREATE TABLE s(a INT PRIMARY KEY, b TEXT) STRICT");
    p.run("INSERT INTO s VALUES(NULL,1)");
    p.run("INSERT OR IGNORE INTO s VALUES(NULL,1)");
    p.run("INSERT INTO s VALUES(1,1); UPDATE s SET a=NULL");
    p.run("CREATE TABLE s2(a INT, b TEXT, PRIMARY KEY(a, b)) STRICT; INSERT INTO s2 VALUES(1,NULL)");
    p.same("SELECT * FROM s");
    p.finish();
}

/// Item 6: RETURNING * with more; what SQLite refuses there.
#[test]
fn returning_forms() {
    let p = Pair::new("r4d-returning");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b, c REAL)");
    p.same("INSERT INTO t VALUES(3,'y','1') RETURNING *, typeof(c)");
    p.same("INSERT INTO t VALUES(4,'z',2) RETURNING a AS x, b+1 y, *");
    p.same("UPDATE t SET b='w' WHERE a=4 RETURNING rowid, *, oid");
    p.run("INSERT INTO t VALUES(5,1,1) RETURNING t.*");
    p.run("INSERT INTO t VALUES(5,1,1) RETURNING count(*)");
    p.run("INSERT INTO t VALUES(5,1,1) RETURNING row_number() OVER ()");
    p.run("UPDATE t SET b=0 RETURNING zz");
    p.run("CREATE TABLE w(k PRIMARY KEY, v) WITHOUT ROWID");
    p.run("INSERT INTO w VALUES(1,2) RETURNING rowid");
    p.same("INSERT INTO w VALUES(2,3) RETURNING *");
    p.same("SELECT * FROM t");
    p.finish();
}

/// Item 12: UPDATE ... FROM with several matching rows: the last one (SQLite's ephemeral table
/// keyed by rowid), the rows in rowid order.
#[test]
fn update_from_several_matches() {
    let p = Pair::new("r4d-update-from");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b); CREATE TABLE s(k, v); INSERT INTO t VALUES(1,1),(2,2),(3,3); INSERT INTO s VALUES(3,'z'),(1,'x'),(1,'y')");
    p.same("UPDATE t SET b=s.v FROM s WHERE s.k=t.a RETURNING *");
    p.same("SELECT * FROM t");
    p.finish();
}

/// Item 14: RETURNING's subqueries see the table after every row is changed.
#[test]
fn returning_after_the_changes() {
    let p = Pair::new("r4d-returning-after");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b INT); INSERT INTO t VALUES(1,2),(5,6)");
    p.same("UPDATE t SET b=b+1 RETURNING b, (SELECT sum(b) FROM t)");
    p.same("INSERT INTO t(b) VALUES(1),(2) RETURNING a, (SELECT count(*) FROM t)");
    p.same("DELETE FROM t RETURNING a, (SELECT count(*) FROM t)");
    p.finish();
}

/// Item 10: a one-row INSERT into a parent whose child's key names a column that isn't unique:
/// nothing to check on INSERT into the parent.
#[test]
fn insert_into_parent_with_mismatched_key() {
    let p = Pair::new("r4d-fk-mismatch");
    p.run("PRAGMA foreign_keys=ON; CREATE TABLE p(a INTEGER PRIMARY KEY, b INT); CREATE TABLE c(x REFERENCES p(b))");
    p.run("INSERT INTO p VALUES(1,5)");
    p.run("INSERT INTO p VALUES(2,6),(3,7)");
    p.run("INSERT INTO c VALUES(5)");
    p.run("DELETE FROM p WHERE a=1");
    p.same("SELECT * FROM p");
    p.finish();
}

/// Item 7: the outer statement's OR clause overrides the trigger body statements' own default
/// (trigger.c: a body statement's OE_Default takes the outer one's).
#[test]
fn outer_or_clause_in_trigger_bodies() {
    let p = Pair::new("r4d-trigger-or");
    p.run("PRAGMA foreign_keys=OFF");
    let setup = |body: &str| format!("DROP TABLE IF EXISTS t; DROP TABLE IF EXISTS u; CREATE TABLE t(a INTEGER PRIMARY KEY, b INT UNIQUE); CREATE TABLE u(x UNIQUE); CREATE TRIGGER tr AFTER INSERT ON t BEGIN {body}; END");
    p.run(&setup("INSERT INTO u VALUES(new.b%2)"));
    p.run("INSERT OR IGNORE INTO t VALUES(1,1),(2,3),(3,4)");
    p.same("SELECT (SELECT group_concat(x) FROM u), a FROM t");
    p.run(&setup("INSERT INTO u VALUES(new.b%2)"));
    p.run("INSERT OR REPLACE INTO t VALUES(1,1),(2,3),(3,4)");
    p.same("SELECT (SELECT group_concat(x) FROM u), (SELECT count(*) FROM u), a FROM t");
    p.run(&setup("INSERT OR IGNORE INTO u VALUES(new.b%2)"));
    p.run("INSERT OR ABORT INTO t VALUES(1,1),(2,3),(3,4)");
    p.same("SELECT * FROM t");
    p.run(&setup("INSERT INTO u VALUES(new.b%2)"));
    p.run("INSERT INTO t VALUES(1,1),(2,3),(3,4)");
    p.same("SELECT * FROM t");
    p.run(&setup("UPDATE u SET x=new.b%2"));
    p.run("INSERT INTO u VALUES(7),(8); INSERT OR IGNORE INTO t VALUES(1,1)");
    p.same("SELECT * FROM u");
    p.finish();
}

/// Item 9: RETURNING of an INSERT or UPDATE of a view, through its INSTEAD OF trigger.
#[test]
fn returning_through_instead_of() {
    let p = Pair::new("r4d-view-returning");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b INT); CREATE VIEW v AS SELECT a, b, a+b AS s FROM t");
    p.run("CREATE TRIGGER ti INSTEAD OF INSERT ON v BEGIN INSERT INTO t VALUES(new.a, new.b); END");
    p.run("CREATE TRIGGER tu INSTEAD OF UPDATE ON v BEGIN UPDATE t SET b=new.b WHERE a=old.a; END");
    p.run("CREATE TRIGGER td INSTEAD OF DELETE ON v BEGIN DELETE FROM t WHERE a=old.a; END");
    p.same("INSERT INTO v VALUES(1,2,3) RETURNING *");
    p.same("INSERT INTO v(a, b) VALUES(4,5) RETURNING a, s");
    p.same("UPDATE v SET b=5 WHERE a=1 RETURNING *");
    p.same("DELETE FROM v WHERE a=4 RETURNING *");
    p.same("SELECT * FROM t");
    p.finish();
}

/// Carried over 4: RAISE with an expression for its message, or NULL.
#[test]
fn raise_with_an_expression() {
    let p = Pair::new("r4d-raise-expr");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b INT); CREATE TRIGGER tr BEFORE INSERT ON t BEGIN SELECT RAISE(ABORT, 'no ' || new.b) WHERE new.b=2; END");
    p.run("INSERT INTO t VALUES(1,1),(2,2),(3,3)");
    p.run("CREATE TABLE u(a INTEGER PRIMARY KEY, b INT); CREATE TRIGGER tu BEFORE INSERT ON u BEGIN SELECT RAISE(FAIL, NULL) WHERE new.b=2; END");
    p.run("INSERT INTO u VALUES(1,1),(2,2),(3,3)");
    p.same("SELECT * FROM t");
    p.same("SELECT * FROM u");
    p.finish();
}

/// Item 13: changes(), total_changes(), last_insert_rowid() as SQLite counts them.
#[test]
fn change_counts() {
    let p = Pair::new("r4d-changes");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b); CREATE TABLE log(x)");
    p.same("SELECT changes(), last_insert_rowid()");
    p.run("INSERT INTO t VALUES(5,1),(7,2)");
    p.same("SELECT changes(), last_insert_rowid()");
    p.run("UPDATE t SET b=b+1");
    p.same("SELECT changes(), last_insert_rowid()");
    p.run("DELETE FROM t WHERE a=5");
    p.same("SELECT changes(), last_insert_rowid()");
    p.run("CREATE TRIGGER tr AFTER INSERT ON t BEGIN INSERT INTO log VALUES(new.a); INSERT INTO log VALUES(new.a); END");
    p.run("INSERT INTO t(b) VALUES(9)");
    p.same("SELECT changes(), last_insert_rowid()");
    p.run("CREATE TABLE z(a)");
    p.same("SELECT changes(), last_insert_rowid()");
    p.run("INSERT OR IGNORE INTO t VALUES(7,0)");
    p.same("SELECT changes(), last_insert_rowid()");
    p.finish();
}

/// Item 15's smaller ones.
#[test]
fn smaller_items() {
    let p = Pair::new("r4d-smaller");
    p.run("PRAGMA foreign_keys=OFF");
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT COLLATE NOCASE UNIQUE, c)");
    p.run("PRAGMA integrity_check(nope)");
    p.same("PRAGMA integrity_check(t)");
    p.run("INSERT INTO t VALUES(1,'x',1) ON CONFLICT DO NOTHING ON CONFLICT(a) DO UPDATE SET c=2");
    p.run("INSERT INTO t VALUES(1,'x',1) ON CONFLICT(b COLLATE BINARY) DO NOTHING");
    p.run("INSERT INTO t VALUES(1,'x',1) ON CONFLICT(b COLLATE nocase) DO NOTHING");
    p.run("INSERT INTO t AS x VALUES(1,'x',1) ON CONFLICT(a) DO UPDATE SET c=x.c+t.c");
    p.run("INSERT INTO t AS x VALUES(1,'x',1) ON CONFLICT(a) DO UPDATE SET c=x.c+1");
    p.same("SELECT * FROM t");
    // RAISE(IGNORE) before an AUTOINCREMENT table's row: sqlite_sequence's row made all the same.
    p.run("CREATE TABLE ai(a INTEGER PRIMARY KEY AUTOINCREMENT, b); CREATE TRIGGER tr BEFORE INSERT ON ai BEGIN SELECT RAISE(IGNORE); END; INSERT INTO ai(b) VALUES(1)");
    p.same("SELECT * FROM sqlite_sequence");
    p.run("INSERT INTO ai VALUES(40,1)");
    p.same("SELECT * FROM sqlite_sequence");
    // The largest rowid taken, AUTOINCREMENT: the file is full.
    p.run("CREATE TABLE mx(a INTEGER PRIMARY KEY AUTOINCREMENT, b); INSERT INTO mx VALUES(9223372036854775807,1)");
    p.run("INSERT INTO mx(b) VALUES(2)");
    p.finish();
}
