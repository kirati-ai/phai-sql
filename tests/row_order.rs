//! The order rows come in without ORDER BY (and the ties ORDER BY leaves), as SQLite gives them:
//! a covering index read whole in place of the table (whereLoopAddBtree's full scan via index,
//! by SQLite's width estimates), and window queries (the windows' passes from the last to the
//! first, each sorting the one before's rows stably, which also decides values over ties).

mod common;
use common::Pair;

#[test]
fn covering_index_scans() {
    let p = Pair::new("order-cover");
    p.run("CREATE TABLE t(x TEXT COLLATE NOCASE, y TEXT, z, w VARCHAR(100), v BLOB(3))");
    p.run("CREATE INDEX ty ON t(y); CREATE INDEX tzy ON t(z, y); CREATE INDEX tw ON t(w); CREATE INDEX tv ON t(v)");
    p.run("INSERT INTO t VALUES ('abc', 'abc', 3, 'q', x'01'), ('ABD', 'ABD', 1, 'b', x'00'), ('b', 'b', 2, 'a', NULL), (NULL, NULL, NULL, NULL, x'02'), ('c', 'a', 2, 'z', x'01')");
    for q in [
        "SELECT y FROM t",
        "SELECT y FROM t WHERE y LIKE 'a%'",
        "SELECT y, z FROM t",
        "SELECT z FROM t",
        "SELECT DISTINCT y FROM t",
        "SELECT group_concat(y) FROM t",
        "SELECT y FROM t LIMIT 2",
        "SELECT y FROM t ORDER BY rowid DESC",
        "SELECT y, rowid FROM t",
        "SELECT w FROM t",
        "SELECT quote(v) FROM t",
        "SELECT y FROM t WHERE z > 1",
        "SELECT x FROM t",
        "SELECT y FROM t ORDER BY z",
        "SELECT z, count(*) FROM t GROUP BY z",
        "SELECT y FROM t UNION ALL SELECT z FROM t",
        "SELECT * FROM (SELECT y FROM t) LIMIT 3",
    ] {
        p.same(q);
    }
    // An INTEGER PRIMARY KEY table: the rowid is in every index's entry.
    p.run("CREATE TABLE u(id INTEGER PRIMARY KEY, name TEXT, n INT); CREATE INDEX un ON u(n); CREATE UNIQUE INDEX uname ON u(name)");
    p.run("INSERT INTO u VALUES (1, 'kiwi', 5), (2, 'apple', 9), (3, 'fig', 1), (4, NULL, 5)");
    for q in ["SELECT id, n FROM u", "SELECT name FROM u", "SELECT id FROM u", "SELECT n, id FROM u WHERE n > 2", "SELECT name, id FROM u"] {
        p.same(q);
    }
    // NOT INDEXED: the table; INDEXED BY: that index, read whole when nothing seeks it.
    p.run("CREATE TABLE t1(x INTEGER, y VARCHAR(8)); CREATE INDEX t1i1 ON t1(x); INSERT INTO t1 VALUES (1, 'true'), (0, 'false'), (NULL, 'NULL'), (2, 'a'), (2, 'b')");
    for q in [
        "SELECT group_concat(x) FROM t1 NOT INDEXED",
        "SELECT group_concat(x) FROM t1",
        "SELECT group_concat(DISTINCT x) FROM t1 NOT INDEXED",
        "SELECT group_concat(x) FROM t1 INDEXED BY t1i1",
        "SELECT y FROM t1 INDEXED BY t1i1",
        "SELECT y FROM t1 NOT INDEXED WHERE x = 2",
        "SELECT y FROM t1 INDEXED BY t1i1 WHERE x = 2",
    ] {
        p.same(q);
    }
    p.run("SELECT y FROM t1 INDEXED BY nope");
    // UPDATE and DELETE still go by the table.
    p.run("CREATE TABLE log(s); CREATE TRIGGER tl AFTER UPDATE ON u BEGIN INSERT INTO log VALUES (new.id); END");
    p.run("UPDATE u SET n = n + 1");
    p.same("SELECT * FROM log");
    p.finish();
}

#[test]
fn window_passes() {
    let p = Pair::new("order-windows");
    p.run("CREATE TABLE t(a, b, c, d); INSERT INTO t VALUES (1, 1, 3, 1), (1, 2, 1, 2), (2, 1, 2, 1), (1, 1, 1, 2), (2, 2, 3, 1), (2, 1, 1, 2), (NULL, 2, 2, 1)");
    for q in [
        "SELECT a, sum(a) OVER (ORDER BY a) FROM t",
        "SELECT rowid, row_number() OVER (PARTITION BY b ORDER BY a) FROM t",
        "SELECT rowid, row_number() OVER (PARTITION BY b) FROM t",
        "SELECT rowid, row_number() OVER () FROM t",
        "SELECT rowid, row_number() OVER (ORDER BY a), row_number() OVER (ORDER BY b) FROM t",
        "SELECT rowid, row_number() OVER (ORDER BY a), row_number() OVER (ORDER BY b), row_number() OVER (ORDER BY c) FROM t",
        "SELECT rowid, row_number() OVER (ORDER BY a), row_number() OVER (ORDER BY b), row_number() OVER (ORDER BY a) FROM t",
        "SELECT rowid, row_number() OVER (ORDER BY a), row_number() OVER (PARTITION BY d ORDER BY b), row_number() OVER (ORDER BY c) FROM t",
        "SELECT rowid, row_number() OVER (ORDER BY a), row_number() OVER (ORDER BY b), sum(c) OVER (ORDER BY a) FROM t",
        "SELECT rowid, rank() OVER (ORDER BY a), row_number() OVER (ORDER BY b), sum(c) OVER (ORDER BY a RANGE BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW), row_number() OVER (ORDER BY d) FROM t",
        "SELECT rowid, row_number() OVER (ORDER BY a), count(*) FILTER (WHERE c > 1) OVER (ORDER BY a), row_number() OVER (ORDER BY d), sum(c) OVER (ORDER BY a) FROM t",
        "SELECT rowid, sum(c) OVER (ORDER BY a ROWS 1 PRECEDING), row_number() OVER (ORDER BY b), count(*) OVER (ORDER BY a) FROM t",
        "SELECT rowid, lag(c) OVER (ORDER BY a), lead(c) OVER (ORDER BY b), ntile(2) OVER (ORDER BY a), cume_dist() OVER (ORDER BY c), percent_rank() OVER (ORDER BY d) FROM t",
        "SELECT a, rank() OVER (ORDER BY a DESC), row_number() OVER (ORDER BY c) FROM t",
        "SELECT a, row_number() OVER w FROM t WINDOW w AS (ORDER BY b, a)",
        "SELECT a, lag(a) OVER (PARTITION BY b ORDER BY c DESC) FROM t WHERE c > 1",
        "SELECT a, first_value(c) OVER (PARTITION BY b ORDER BY a), group_concat(c) OVER (ORDER BY d) FROM t",
    ] {
        p.same(q);
    }
    p.finish();
}
