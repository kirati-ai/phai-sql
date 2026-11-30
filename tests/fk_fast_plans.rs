//! The fast plans with foreign keys on (2026-11-30: the server turns them on for every database,
//! and they switched the fast plans off even for a table no key touches, doubling a prepared
//! INSERT's time). A table no key touches takes them; a table a key touches never does while the
//! keys are on, though its plan was kept while they were off.

mod common;
use common::Pair;

#[test]
fn keys_still_checked_after_a_plan_kept_without_them() {
    let p = Pair::new("fkfast-kept");
    p.run("PRAGMA foreign_keys = OFF");
    p.run("CREATE TABLE parent(id INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE child(id INTEGER PRIMARY KEY, pid INTEGER REFERENCES parent(id))");
    p.run("CREATE TABLE free(id INTEGER PRIMARY KEY, v TEXT)");
    p.run("INSERT INTO parent VALUES (1)");
    // Kept while the keys are off: an orphan goes in (as in SQLite).
    for i in 1..=3 {
        p.run(&format!("INSERT INTO child VALUES ({i}, 99)"));
        p.run(&format!("UPDATE child SET pid = 98 WHERE id = {i}"));
        p.run(&format!("INSERT INTO free VALUES ({i}, 'v{i}')"));
    }
    p.run("PRAGMA foreign_keys = ON");
    // The same shapes now: the child's must fail on its key, the free table's go on.
    for i in 4..=6 {
        p.run(&format!("INSERT INTO child VALUES ({i}, 99)"));
        p.run(&format!("UPDATE child SET pid = 97 WHERE id = {}", i - 3));
        p.run(&format!("INSERT INTO free VALUES ({i}, 'v{i}')"));
        p.run(&format!("UPDATE free SET v = 'w{i}' WHERE id = {}", i - 3));
        p.run(&format!("DELETE FROM parent WHERE id = 1"));
    }
    p.run("INSERT INTO child VALUES (10, 1)");
    p.same("SELECT * FROM child ORDER BY id");
    p.same("SELECT * FROM free ORDER BY id");
    p.same("SELECT * FROM parent");
    p.finish();
}
