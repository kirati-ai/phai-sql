//! RIGHT and FULL OUTER JOIN (sqlite.org/lang_select.html), against SQLite.

mod common;
use common::Pair;

fn setup(p: &Pair) {
    p.run("CREATE TABLE a(id INTEGER PRIMARY KEY, x TEXT)");
    p.run("CREATE TABLE b(id INTEGER PRIMARY KEY, aid INT, y TEXT)");
    p.run("CREATE TABLE c(bid INT, z TEXT)");
    p.run("CREATE INDEX b_aid ON b(aid)");
    p.run("INSERT INTO a VALUES (1, 'a1'), (2, 'a2'), (3, 'a3')");
    p.run("INSERT INTO b VALUES (10, 1, 'b10'), (11, 1, 'b11'), (12, 4, 'b12'), (13, NULL, 'b13')");
    p.run("INSERT INTO c VALUES (10, 'c10'), (12, 'c12'), (99, 'c99')");
}

#[test]
fn right_join() {
    let p = Pair::new("right-join");
    setup(&p);
    p.same("SELECT a.id, a.x, b.id, b.y FROM a RIGHT JOIN b ON a.id = b.aid ORDER BY b.id, a.id");
    p.same("SELECT * FROM a RIGHT OUTER JOIN b ON b.aid = a.id ORDER BY b.id");
    p.same("SELECT a.x, b.y FROM a RIGHT JOIN b ON a.id = b.aid WHERE a.id IS NULL ORDER BY b.y");
    p.same("SELECT a.x, b.y FROM a RIGHT JOIN b ON a.id = b.aid WHERE b.y <> 'b13' ORDER BY b.y, a.x");
    p.same("SELECT a.x, b.y FROM a RIGHT JOIN b ON a.id = b.aid AND b.y = 'b10' ORDER BY b.y, a.x");
    p.same("SELECT count(*), count(a.id), count(b.id) FROM a RIGHT JOIN b ON a.id = b.aid");
    // A subquery on the right, and three tables.
    p.same("SELECT a.x, s.y FROM a RIGHT JOIN (SELECT aid, y FROM b WHERE id > 10) AS s ON s.aid = a.id ORDER BY s.y");
    p.same("SELECT a.x, b.y, c.z FROM a JOIN b ON a.id = b.aid RIGHT JOIN c ON c.bid = b.id ORDER BY c.z");
    p.same("SELECT a.x, b.y, c.z FROM a RIGHT JOIN b ON a.id = b.aid LEFT JOIN c ON c.bid = b.id ORDER BY b.y");
    p.finish();
}

#[test]
fn full_join() {
    let p = Pair::new("full-join");
    setup(&p);
    p.same("SELECT a.id, a.x, b.id, b.y FROM a FULL JOIN b ON a.id = b.aid ORDER BY a.id, b.id");
    p.same("SELECT a.x, b.y FROM a FULL OUTER JOIN b ON a.id = b.aid WHERE a.id IS NULL OR b.id IS NULL ORDER BY a.x, b.y");
    p.same("SELECT count(*), count(a.id), count(b.id) FROM a FULL JOIN b ON a.id = b.aid");
    p.same("SELECT coalesce(a.x, '-'), coalesce(c.z, '-') FROM a FULL JOIN c ON c.bid = a.id * 10 ORDER BY 1, 2");
    p.same("SELECT a.x, b.y, c.z FROM a FULL JOIN b ON a.id = b.aid FULL JOIN c ON c.bid = b.id ORDER BY 1, 2, 3");
    p.same("SELECT a.x, b.y FROM a FULL JOIN b ON a.id = b.aid ORDER BY 1, 2 LIMIT 3");
    p.finish();
}
