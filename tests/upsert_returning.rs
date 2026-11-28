//! Upsert (INSERT ... ON CONFLICT, sqlite.org/lang_upsert.html) and RETURNING
//! (lang_returning.html), against SQLite.

mod common;
use common::Pair;

#[test]
fn upsert_do_nothing_and_do_update() {
    let p = Pair::new("upsert");
    p.run("CREATE TABLE vocab(word TEXT PRIMARY KEY, count INTEGER DEFAULT 1)");
    p.run("INSERT INTO vocab(word) VALUES ('jovial') ON CONFLICT(word) DO UPDATE SET count = count + 1");
    p.run("INSERT INTO vocab(word) VALUES ('jovial') ON CONFLICT(word) DO UPDATE SET count = count + 1");
    p.run("INSERT INTO vocab(word) VALUES ('jovial'), ('happy'), ('jovial') ON CONFLICT(word) DO UPDATE SET count = vocab.count + 10");
    p.run("INSERT INTO vocab VALUES ('happy', 100) ON CONFLICT DO NOTHING");
    p.run("INSERT INTO vocab VALUES ('happy', 100) ON CONFLICT(word) DO UPDATE SET count = excluded.count WHERE excluded.count > vocab.count");
    p.run("INSERT INTO vocab VALUES ('happy', 5) ON CONFLICT(word) DO UPDATE SET count = excluded.count WHERE excluded.count > vocab.count");
    p.same("SELECT * FROM vocab ORDER BY word");
    // A target that is no uniqueness constraint.
    p.run("INSERT INTO vocab VALUES ('x', 1) ON CONFLICT(count) DO NOTHING");
    p.finish();
}

#[test]
fn upsert_on_the_rowid_and_on_several_constraints() {
    let p = Pair::new("upsert-many");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, email TEXT UNIQUE, name TEXT, hits INT DEFAULT 0)");
    p.run("INSERT INTO t VALUES (1, 'a@x', 'Ann', 0), (2, 'b@x', 'Bob', 0)");
    p.run("INSERT INTO t VALUES (1, 'new@x', 'Ann2', 0) ON CONFLICT(id) DO UPDATE SET name = excluded.name, hits = hits + 1");
    p.run("INSERT INTO t VALUES (9, 'b@x', 'Bobby', 0) ON CONFLICT(email) DO UPDATE SET hits = hits + 1, name = excluded.name || '!'");
    // Two clauses: each for its own constraint.
    p.run("INSERT INTO t VALUES (2, 'zz@x', 'B', 0) ON CONFLICT(email) DO NOTHING ON CONFLICT(id) DO UPDATE SET hits = hits + 100");
    p.run("INSERT INTO t VALUES (3, 'a@x', 'C', 0) ON CONFLICT(email) DO NOTHING ON CONFLICT(id) DO UPDATE SET hits = hits + 100");
    // A conflict no clause covers fails as usual.
    p.run("INSERT INTO t VALUES (4, 'a@x', 'D', 0) ON CONFLICT(id) DO NOTHING");
    // The update itself breaking a constraint fails too.
    p.run("INSERT INTO t VALUES (1, 'q@x', 'E', 0) ON CONFLICT(id) DO UPDATE SET email = 'b@x'");
    // Parameters and excluded.rowid-less tables.
    p.run("CREATE TABLE kv(k TEXT, v TEXT, UNIQUE(k))");
    p.run("INSERT INTO kv VALUES ('a', '1'), ('b', '2')");
    p.run("INSERT INTO kv SELECT k, v || v FROM kv WHERE true ON CONFLICT(k) DO UPDATE SET v = excluded.v");
    p.same("SELECT * FROM t ORDER BY id");
    p.same("SELECT * FROM kv ORDER BY k");
    p.finish();
}

#[test]
fn returning_rows() {
    let p = Pair::new("returning");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL DEFAULT 1.5)");
    p.same("INSERT INTO t(name) VALUES ('a'), ('b') RETURNING id, name, price * 2");
    p.same("INSERT INTO t VALUES (10, 'c', 3) RETURNING *");
    p.same("INSERT INTO t(name) VALUES ('d') RETURNING rowid, upper(name) AS big");
    p.same("UPDATE t SET price = price + 1 WHERE id > 1 RETURNING id, price");
    p.same("DELETE FROM t WHERE name IN ('a', 'c') RETURNING name, id");
    p.same("UPDATE t SET name = name || '!' WHERE id = 999 RETURNING id");
    p.same("INSERT INTO t VALUES (2, 'dup', 0) ON CONFLICT(id) DO UPDATE SET name = excluded.name RETURNING id, name");
    p.same("INSERT INTO t VALUES (2, 'dup2', 0) ON CONFLICT DO NOTHING RETURNING id");
    p.same("SELECT * FROM t ORDER BY id");
    p.finish();
}
