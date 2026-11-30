//! Review 4d, foreign keys: a row that is its own parent (its key changed, with and without an
//! ON UPDATE action), PRAGMA foreign_key_check with a parent table missing and of a WITHOUT
//! ROWID child, DROP TABLE of a child while deferred violations are outstanding, and the
//! dropped table's own triggers not firing for the DELETE that DROP runs first.

mod common;
use common::Pair;

/// UPDATE n SET id=2 of the row (1,1): its child (itself) is left with no parent.
#[test]
fn a_row_its_own_parent() {
    let p = Pair::new("r4d-fk-self");
    p.run("PRAGMA foreign_keys=ON; CREATE TABLE n(id INTEGER PRIMARY KEY, up REFERENCES n(id), x); INSERT INTO n VALUES(1,1,0)");
    p.run("UPDATE n SET id=2");
    p.run("UPDATE n SET id=2 WHERE id=1");
    p.run("UPDATE n SET x=1");
    p.same("SELECT * FROM n ORDER BY id");
    // Its key and its reference changed together: still its own parent.
    p.run("UPDATE n SET id=2, up=2");
    p.same("SELECT * FROM n ORDER BY id");
    // Another row's parent, then not.
    p.run("INSERT INTO n VALUES(3,2,0)");
    p.run("UPDATE n SET id=4 WHERE id=2");
    p.run("DELETE FROM n WHERE id=3");
    p.run("UPDATE n SET id=4 WHERE id=2");
    p.same("SELECT * FROM n ORDER BY id");
    p.run("DELETE FROM n WHERE id=4");
    p.same("SELECT * FROM n ORDER BY id");
    // A row whose parent is missing (made with keys off): any UPDATE of it fails, as SQLite
    // always looks a table's reference to itself up again.
    p.run("PRAGMA foreign_keys=OFF; INSERT INTO n VALUES(7,9,0); PRAGMA foreign_keys=ON");
    p.run("UPDATE n SET x=5 WHERE id=7");
    p.same("SELECT * FROM n ORDER BY id");
    p.finish();
}

/// The ON UPDATE action reaches the row itself (SQLite's action trigger runs once it is written).
#[test]
fn a_row_its_own_parent_with_actions() {
    let p = Pair::new("r4d-fk-self-actions");
    p.run("PRAGMA foreign_keys=ON");
    p.run("CREATE TABLE m(id INTEGER PRIMARY KEY, up REFERENCES m(id) ON UPDATE CASCADE); INSERT INTO m VALUES(1,1)");
    p.run("UPDATE m SET id=2");
    p.same("SELECT * FROM m ORDER BY id");
    p.run("CREATE TABLE s(id INTEGER PRIMARY KEY, up REFERENCES s(id) ON UPDATE SET NULL); INSERT INTO s VALUES(1,1),(5,1)");
    p.run("UPDATE s SET id=2 WHERE id=1");
    p.same("SELECT * FROM s ORDER BY id");
    p.run("CREATE TABLE d(id INTEGER PRIMARY KEY, up REFERENCES d(id) ON UPDATE SET DEFAULT DEFAULT 2); INSERT INTO d VALUES(1,1),(2,NULL)");
    p.run("UPDATE d SET id=3 WHERE id=1");
    p.same("SELECT * FROM d ORDER BY id");
    p.run("CREATE TABLE r(id INTEGER PRIMARY KEY, up REFERENCES r(id) ON UPDATE RESTRICT); INSERT INTO r VALUES(1,1)");
    p.run("UPDATE r SET id=2");
    p.same("SELECT * FROM r ORDER BY id");
    p.run("CREATE TABLE q(id INTEGER PRIMARY KEY, up REFERENCES q(id) DEFERRABLE INITIALLY DEFERRED); INSERT INTO q VALUES(1,1)");
    p.run("BEGIN; UPDATE q SET id=2; UPDATE q SET up=2; COMMIT");
    p.run("BEGIN; UPDATE q SET id=3");
    p.run("COMMIT");
    p.run("ROLLBACK");
    p.same("SELECT * FROM q ORDER BY id");
    p.finish();
}

/// Rows (1,1),(2,1) ON UPDATE CASCADE, UPDATE n SET id=id+10: the second row, changed by the
/// first's cascade, is read again before it is updated (SQLite: 11|11, 12|11).
#[test]
#[ignore = "needs dml.rs's UPDATE to read each row again when a foreign key action may have changed it (the `whole` scan's values are stale)"]
fn a_cascade_into_rows_the_update_has_still_to_do() {
    let p = Pair::new("r4d-fk-self-cascade");
    p.run("PRAGMA foreign_keys=ON; CREATE TABLE n(id INTEGER PRIMARY KEY, up REFERENCES n(id) ON UPDATE CASCADE); INSERT INTO n VALUES(1,1),(2,1)");
    p.run("UPDATE n SET id=id+10");
    p.same("SELECT * FROM n ORDER BY id");
    p.finish();
}

/// A child whose parent is missing (made with keys off), its key set to the value it has: SQLite
/// looks the parent up for each column the SET names, changed or not.
#[test]
#[ignore = "needs dml.rs to call fk_update_set with the SET's columns (targets) instead of fk_update"]
fn a_dangling_child_set_to_the_same_value() {
    let p = Pair::new("r4d-fk-same-value");
    p.run("PRAGMA foreign_keys=OFF; CREATE TABLE p(a INTEGER PRIMARY KEY); CREATE TABLE t(d REFERENCES p, e); INSERT INTO t VALUES(1,0); PRAGMA foreign_keys=ON");
    p.run("UPDATE t SET e=1");
    p.run("UPDATE t SET d=1");
    p.same("SELECT * FROM t");
    p.finish();
}

#[test]
fn foreign_key_check_missing_parent_and_without_rowid() {
    let p = Pair::new("r4d-fk-check");
    p.run("PRAGMA foreign_keys=OFF; CREATE TABLE p(a INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE c(x REFERENCES p, y, z, FOREIGN KEY(z) REFERENCES q); INSERT INTO p VALUES(1); INSERT INTO c VALUES(1,0,5),(NULL,0,NULL),(7,0,6),(1,0,NULL)");
    p.same("PRAGMA foreign_key_check(c)");
    p.same("PRAGMA foreign_key_check");
    p.run("CREATE TABLE w(k PRIMARY KEY, x REFERENCES p) WITHOUT ROWID; INSERT INTO w VALUES('b',99),('a',1),('c',98)");
    p.same("PRAGMA foreign_key_check(w)");
    // The parent named as the key names it.
    p.run("CREATE TABLE c2(x REFERENCES P); INSERT INTO c2 VALUES(5),(1)");
    p.same("PRAGMA foreign_key_check(c2)");
    // Keys in their columns' order across several of them, row by row.
    p.run("CREATE TABLE c3(x REFERENCES p, y REFERENCES p); INSERT INTO c3 VALUES(8,9),(1,9),(8,1)");
    p.same("PRAGMA foreign_key_check(c3)");
    p.finish();
}

/// BEGIN; DELETE FROM p; DROP TABLE t; COMMIT with t a child by a deferred key: dropping t takes
/// its violations off.
#[test]
fn drop_a_child_with_deferred_violations() {
    let p = Pair::new("r4d-fk-drop-child");
    p.run("PRAGMA foreign_keys=ON; CREATE TABLE p(a INTEGER PRIMARY KEY); CREATE TABLE t(b REFERENCES p DEFERRABLE INITIALLY DEFERRED); INSERT INTO p VALUES(1); INSERT INTO t VALUES(1),(1),(NULL)");
    p.run("BEGIN; DELETE FROM p; DROP TABLE t; COMMIT");
    p.same("SELECT name FROM sqlite_schema ORDER BY name");
    // A violation of another table's stays.
    p.run("CREATE TABLE t1(b REFERENCES p DEFERRABLE INITIALLY DEFERRED); CREATE TABLE t2(b REFERENCES p DEFERRABLE INITIALLY DEFERRED); INSERT INTO p VALUES(2); INSERT INTO t1 VALUES(2); INSERT INTO t2 VALUES(2)");
    p.run("BEGIN; DELETE FROM p; DROP TABLE t1");
    p.run("COMMIT");
    p.run("ROLLBACK");
    p.same("SELECT name FROM sqlite_schema ORDER BY name");
    p.same("SELECT * FROM t1");
    p.finish();
}

/// DROP TABLE of a parent deletes its rows first (its children's actions run) without firing
/// the table's own DELETE triggers.
#[test]
fn drop_a_parent_without_its_triggers() {
    let p = Pair::new("r4d-fk-drop-parent");
    p.run(
        "PRAGMA foreign_keys=ON; CREATE TABLE log(x); CREATE TABLE pp(a INTEGER PRIMARY KEY); CREATE TABLE cc(b REFERENCES pp ON DELETE CASCADE);
         CREATE TRIGGER tg AFTER DELETE ON pp BEGIN INSERT INTO log VALUES(old.a); END;
         CREATE TRIGGER tc AFTER DELETE ON cc BEGIN INSERT INTO log VALUES('cc ' || old.b); END;
         INSERT INTO pp VALUES(1),(2); INSERT INTO cc VALUES(1),(2),(2)",
    );
    p.run("DROP TABLE pp");
    p.same("SELECT * FROM log ORDER BY x");
    p.same("SELECT * FROM cc");
    p.finish();
}

/// (Triggers, in this file as the review's item 15 lists it.) `AFTER UPDATE OF a, c` with a the
/// rowid's alias: SQLite matches UPDATE OF against the SET's names, so `SET rowid = 9` fires it
/// not, `SET a = 10` does.
#[test]
#[ignore = "needs dml.rs's UPDATE to call fire_names with the SET's names as written (it passes column indexes, and rowid is the alias's)"]
fn update_of_the_rowid_alias_by_another_name() {
    let p = Pair::new("r4d-trigger-update-of");
    p.run("CREATE TABLE log(x); CREATE TABLE t(a INTEGER PRIMARY KEY, b, c); CREATE TRIGGER tr AFTER UPDATE OF a, c ON t BEGIN INSERT INTO log VALUES(new.a); END; INSERT INTO t VALUES(1,2,3)");
    p.run("UPDATE t SET rowid=9");
    p.run("UPDATE t SET a=10");
    p.run("UPDATE t SET \"C\"=4");
    p.same("SELECT * FROM log ORDER BY x");
    p.finish();
}
