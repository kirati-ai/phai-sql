//! The differences from SQLite that writing the SQL guide (docs/learn) found, each compared with
//! SQLite: changes() after an INSTEAD OF trigger, three error messages, a compound's ORDER BY by
//! a later SELECT's names, an aggregate's own ORDER BY (and FILTER as a real filter), and the
//! indexes a PRIMARY KEY or UNIQUE makes and a LIKE's prefix steering a search (the rows, and
//! their order, as SQLite gives them).

mod common;
use common::Pair;

#[test]
fn instead_of_changes_nothing() {
    let p = Pair::new("guide-instead-of");
    p.run("CREATE TABLE t(a); CREATE VIEW v AS SELECT a FROM t");
    p.run("CREATE TRIGGER ti INSTEAD OF INSERT ON v BEGIN INSERT INTO t VALUES (new.a); INSERT INTO t VALUES (new.a + 1); END");
    p.run("CREATE TRIGGER tu INSTEAD OF UPDATE ON v BEGIN UPDATE t SET a = new.a WHERE a = old.a; END");
    p.run("CREATE TRIGGER td INSTEAD OF DELETE ON v BEGIN DELETE FROM t WHERE a = old.a; END");
    p.run("INSERT INTO v VALUES (1), (5)");
    p.same("SELECT changes(), total_changes()");
    p.run("UPDATE v SET a = a * 10 WHERE a > 1");
    p.same("SELECT changes(), total_changes()");
    p.run("DELETE FROM v WHERE a > 20");
    p.same("SELECT changes(), total_changes()");
    // Inside a trigger too: the INSTEAD OF rows add nothing to total_changes.
    p.run("CREATE TABLE log(n); CREATE TRIGGER tl AFTER INSERT ON log BEGIN INSERT INTO v VALUES (new.n); END");
    p.run("INSERT INTO log VALUES (100)");
    p.same("SELECT changes(), total_changes()");
    p.same("SELECT a FROM t ORDER BY a");
    p.finish();
}

#[test]
fn messages() {
    let p = Pair::new("guide-messages");
    p.run("CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 2), (3, 4)");
    // An aggregate in WHERE: resolve.c's message in a query that is no aggregate, the code
    // generator's in one that is.
    p.run("SELECT a FROM t WHERE a > avg(a)");
    p.run("SELECT count(*) FROM t WHERE a > avg(a)");
    p.run("SELECT a FROM t WHERE a > avg(a) GROUP BY b");
    p.run("SELECT a FROM t WHERE EXISTS (SELECT 1 WHERE count(*) > 0)");
    p.run("SELECT a, sum(a) AS s FROM t WHERE s > 1");
    // ORDER BY or LIMIT before a UNION, INTERSECT or EXCEPT: the one nearest the end is named.
    p.run("SELECT a FROM t ORDER BY a UNION SELECT b FROM t");
    p.run("SELECT a FROM t LIMIT 1 UNION ALL SELECT b FROM t");
    p.run("SELECT a FROM t ORDER BY a LIMIT 1 UNION SELECT b FROM t LIMIT 1 INTERSECT SELECT 1 ORDER BY 1");
    p.run("SELECT a FROM t ORDER BY a EXCEPT SELECT b FROM t");
    p.run("VALUES (1) ORDER BY 1 UNION SELECT 2");
    p.same("SELECT * FROM (SELECT a FROM t ORDER BY a DESC LIMIT 1) UNION SELECT 9");
    p.same("SELECT a FROM t ORDER BY a LIMIT 1");
    // A window function's alias where windows aren't allowed.
    p.run("SELECT a, row_number() OVER () AS rn FROM t WHERE rn > 1");
    p.run("SELECT a, row_number() OVER () AS rn FROM t GROUP BY rn");
    p.same("SELECT a, row_number() OVER () AS rn FROM t ORDER BY rn DESC");
    p.same("SELECT a, row_number() OVER () AS b FROM t WHERE b > 2");
    p.finish();
}

#[test]
fn compound_order_by_names() {
    let p = Pair::new("guide-compound-order");
    p.run("CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 2), (3, 4); CREATE TABLE u(c, d); INSERT INTO u VALUES (5, 0), (0, 9)");
    for q in [
        "SELECT a FROM t UNION SELECT c AS z FROM u ORDER BY z",
        "SELECT a FROM t UNION SELECT c FROM u ORDER BY c",
        "SELECT a AS x FROM t UNION SELECT c AS y FROM u ORDER BY y DESC",
        "SELECT a, b FROM t UNION ALL SELECT c, d FROM u ORDER BY d",
        "SELECT a FROM t UNION SELECT c FROM u ORDER BY u.c",
        "SELECT a FROM t UNION SELECT c FROM u ORDER BY t.a",
        "SELECT a FROM t UNION SELECT c FROM u UNION SELECT 7 AS q ORDER BY q",
        "SELECT a AS c FROM t UNION SELECT a FROM t ORDER BY a",
        "SELECT a, b FROM t UNION SELECT d, c FROM u ORDER BY c",
        "SELECT a FROM t UNION SELECT c FROM u ORDER BY a COLLATE nocase",
        "SELECT a + 1 FROM t UNION SELECT c FROM u ORDER BY a + 1 DESC",
        "SELECT a + 1 FROM t UNION SELECT c FROM u ORDER BY t.a + 1 DESC",
        "SELECT a, b FROM t UNION SELECT c, d FROM u ORDER BY d, 1",
        "SELECT count(*) FROM t UNION SELECT c FROM u ORDER BY count(*)",
        "SELECT max(a) AS m FROM t UNION SELECT c FROM u ORDER BY m",
        "SELECT t.a FROM t, u WHERE t.a = 1 UNION SELECT 2 ORDER BY a",
    ] {
        p.same(q);
    }
    p.run("SELECT a FROM t UNION SELECT c FROM u ORDER BY b");
    p.run("SELECT a FROM t UNION SELECT c FROM u ORDER BY c + 1");
    p.run("SELECT a FROM t UNION SELECT c FROM u ORDER BY x, c");
    p.run("SELECT a FROM t UNION SELECT c FROM u ORDER BY 3");
    p.finish();
}

#[test]
fn aggregate_order_by() {
    let p = Pair::new("guide-agg-order");
    p.run("CREATE TABLE t(a, b, g); INSERT INTO t VALUES (1, 'x', 1), (3, 'y', 1), (2, 'z', 2), (5, 'w', 1), (NULL, 'n', 2), (3, 'Y', 2), (2.5, 'x', 2)");
    for q in [
        "SELECT group_concat(b ORDER BY a DESC) FROM t",
        "SELECT g, string_agg(b, '-' ORDER BY a) FROM t GROUP BY g",
        "SELECT group_concat(DISTINCT b ORDER BY a) FROM t",
        "SELECT sum(a ORDER BY b), avg(a ORDER BY b), total(a ORDER BY a DESC), count(a ORDER BY b) FROM t",
        "SELECT json_group_array(a ORDER BY b) FROM t",
        "SELECT g, json_group_object(b, a ORDER BY a DESC) FROM t GROUP BY g",
        "SELECT group_concat(b ORDER BY a) FILTER (WHERE a > 1) FROM t",
        "SELECT group_concat(b, ',' ORDER BY a NULLS LAST, b DESC) FROM t",
        // A number in an aggregate's ORDER BY is a constant: the rows keep their order.
        "SELECT group_concat(b ORDER BY 1) FROM t",
        "SELECT (SELECT group_concat(b ORDER BY t.a) FROM t AS x) FROM t",
        "SELECT group_concat(b ORDER BY (SELECT 1)) FROM t",
        // min() and max() take no notice of it.
        "SELECT max(a ORDER BY b), min(a ORDER BY b) FROM t",
        // DISTINCT ordered by itself: equal ones are one.
        "SELECT group_concat(DISTINCT b ORDER BY b COLLATE nocase) FROM t",
        "SELECT group_concat(DISTINCT b COLLATE nocase ORDER BY b COLLATE nocase DESC) FROM t",
        "SELECT count(ORDER BY a) FROM t",
        "SELECT group_concat(b ORDER BY a), row_number() OVER () FROM t",
        "SELECT group_concat(a ORDER BY b COLLATE nocase, a) FROM t",
        "SELECT g, group_concat(b ORDER BY a) FROM t GROUP BY g HAVING group_concat(b ORDER BY a DESC) LIKE 'w%'",
    ] {
        p.same(q);
    }
    p.run("SELECT abs(a ORDER BY b) FROM t");
    p.run("SELECT max(a, b ORDER BY b) FROM t");
    p.run("SELECT group_concat(b ORDER BY a) OVER () FROM t");
    p.run("SELECT group_concat(b ORDER BY a) FILTER (WHERE a > 1) OVER () FROM t");
    p.run("SELECT row_number(a ORDER BY b) OVER () FROM t");
    p.run("SELECT count(* ORDER BY a) FROM t");
    p.run("SELECT group_concat(b ORDER BY max(a)) FROM t");
    p.run("SELECT nosuch(a ORDER BY a) FROM t");
    // In a view, read back from the schema.
    p.run("CREATE VIEW v AS SELECT g, group_concat(b, '' ORDER BY a DESC, b) AS s FROM t GROUP BY g");
    p.same("SELECT * FROM v");
    p.finish();
}

#[test]
fn filter_is_a_filter() {
    let p = Pair::new("guide-filter");
    p.run("CREATE TABLE t(a, b, g); INSERT INTO t VALUES (1, 'x', 1), (3, 'y', 1), (NULL, 'q', 1), (7, 'k', 2); CREATE INDEX ta ON t(a)");
    for q in [
        // json_group_array keeps NULLs: a row left out is not a NULL given to it.
        "SELECT json_group_array(a) FILTER (WHERE a > 1) FROM t",
        "SELECT json_group_array(a ORDER BY b DESC) FILTER (WHERE b <> 'y') FROM t",
        "SELECT count(a) FILTER (WHERE b = 'q') FROM t",
        "SELECT count(*) FILTER (WHERE a > 1) FROM t",
        "SELECT count(*) FILTER (WHERE a > 1) FROM t WHERE a > 0",
        "SELECT count() FILTER (WHERE a > 1) FROM t",
        "SELECT g, count(*) FILTER (WHERE a IS NULL), sum(a) FILTER (WHERE g = 1), max(a) FILTER (WHERE a < 5), min(b) FILTER (WHERE a > 1) FROM t GROUP BY g",
        "SELECT count(DISTINCT g) FILTER (WHERE a > 2) FROM t",
        "SELECT b, max(a) FILTER (WHERE a < 5) FROM t",
        "SELECT json_group_object(b, a) FILTER (WHERE a > 1) FROM t",
        "SELECT group_concat(b) FILTER (WHERE a > 1), row_number() OVER () FROM t",
    ] {
        p.same(q);
    }
    p.run("SELECT sum(a) FILTER (WHERE count(*) > 0) FROM t");
    p.run("SELECT abs(a) FILTER (WHERE a > 1) FROM t");
    p.run("SELECT random() FILTER (WHERE a > 1) FROM t");
    p.run("SELECT sum() FILTER (WHERE a > 1) FROM t");
    p.run("SELECT row_number() FILTER (WHERE a > 1) FROM t");
    p.run("SELECT row_number() FILTER (WHERE a > 1) OVER () FROM t");
    p.finish();
}

#[test]
fn constraint_indexes_and_like_prefixes() {
    for tail in ["", " WITHOUT ROWID"] {
        let p = Pair::new(if tail.is_empty() { "guide-autoindex" } else { "guide-autoindex-wr" });
        p.run(&format!("CREATE TABLE oi(order_id INTEGER, product_id INTEGER, qty, sku TEXT UNIQUE COLLATE NOCASE, PRIMARY KEY(order_id, product_id)){tail}"));
        p.run("INSERT INTO oi VALUES (9, 5, 1, 'a'), (1, 1, 1, 'B'), (9, 2, 2, 'c'), (9, 1, 3, 'D'), (2, 7, 1, 'e')");
        // No ORDER BY: the rows come in the index's order, as SQLite reads them.
        p.same("SELECT * FROM oi WHERE order_id = 9");
        p.same("SELECT * FROM oi WHERE order_id = 9 AND product_id > 1");
        p.same("SELECT * FROM oi WHERE order_id > 1");
        p.same("SELECT * FROM oi WHERE sku = 'b'");
        p.same("SELECT qty FROM oi WHERE order_id = 9 AND product_id = 2");
        p.finish();
    }
    let p = Pair::new("guide-like-prefix");
    p.run("CREATE TABLE t(x TEXT COLLATE NOCASE, y TEXT, n INT); CREATE INDEX tx ON t(x); CREATE INDEX ty ON t(y)");
    p.run("INSERT INTO t VALUES ('abc', 'abc', 1), ('ABD', 'ABD', 2), ('abz', 'abz', 3), ('b', 'b', 4), (x'616263', x'616263', 5), (12, 12, 6), ('a_c', 'a_c', 7), ('ab%', 'ab%', 8), ('ab', 'ab', 9), ('aB', 'aB', 10), ('กาแฟ', 'กาแฟ', 11), ('กาน้ำ', 'กาน้ำ', 12), (NULL, NULL, 13), ('a@', 'a@', 14), ('A[', 'A[', 15), (x'4142', x'4142', 16), ('ab' || char(0) || 'z', 'ab' || char(0) || 'z', 17)");
    for q in [
        // A NOCASE index for LIKE: text in the range, then BLOBs that match too.
        "SELECT n FROM t WHERE x LIKE 'ab%'",
        "SELECT n FROM t WHERE x LIKE 'AB%'",
        "SELECT n FROM t WHERE x LIKE 'ab'",
        "SELECT n FROM t WHERE x LIKE 'a@%'",
        "SELECT n FROM t WHERE x LIKE '1%'",
        "SELECT n FROM t WHERE x LIKE 'a\\_%' ESCAPE '\\'",
        "SELECT n FROM t WHERE x LIKE 'กา%'",
        "SELECT n FROM t WHERE x LIKE 'z%'",
        "SELECT n FROM t WHERE x LIKE 'a%' AND x >= 'ab'",
        "SELECT n FROM t WHERE x NOT LIKE 'ab%'",
        "SELECT count(*) FROM t WHERE x LIKE 'ab%'",
        // A BINARY index for GLOB.
        "SELECT n FROM t WHERE y GLOB 'ab*'",
        "SELECT n FROM t WHERE y GLOB 'กา*'",
        "SELECT n FROM t WHERE y GLOB 'a[bB]*'",
        // LIKE on a BINARY index: not steered.
        "SELECT n FROM t WHERE y LIKE 'ab%'",
    ] {
        p.same(q);
    }
    p.finish();
}

/// A `?` in ORDER BY (or LIMIT) kept its number. Reading ahead for "ORDER BY before UNION"
/// numbered it twice, so `ORDER BY f(x, ?)` sorted by NULL (2026-12-02, found by tests/vector.rs).
#[test]
fn parameters_in_order_by_and_limit() {
    use rusqlite::types::Value as SV;
    let db = phai_sql::Database::in_memory().unwrap();
    let c = rusqlite::Connection::open_in_memory().unwrap();
    let setup = "CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 'x'), (5, 'y'), (3, 'z'), (4, 'w'), (2, 'v')";
    db.execute(setup, &[]).unwrap();
    c.execute_batch(setup).unwrap();
    for (sql, params) in [
        ("SELECT a FROM t ORDER BY abs(a - ?)", vec![3i64]),
        ("SELECT a FROM t ORDER BY abs(a - ?) LIMIT 2", vec![4]),
        ("SELECT a FROM t ORDER BY abs(a - ?1) DESC, a LIMIT ?2", vec![2, 3]),
        ("SELECT a FROM t WHERE a > ? ORDER BY a * ? LIMIT ? OFFSET ?", vec![1, -1, 2, 1]),
        ("SELECT a FROM t ORDER BY a LIMIT ? OFFSET ?", vec![2, 2]),
        ("SELECT a FROM t ORDER BY abs(a - :p), :q", vec![3, 1]),
        ("SELECT a FROM t UNION SELECT a + ? FROM t ORDER BY 1 LIMIT ?", vec![10, 7]),
    ] {
        let ours: Vec<i64> = db.query(sql, &params.iter().map(|p| phai_sql::Value::Integer(*p)).collect::<Vec<_>>()).unwrap().rows.iter().map(|r| match r[0] { phai_sql::Value::Integer(i) => i, _ => -1 }).collect();
        let mut st = c.prepare(sql).unwrap();
        let ps: Vec<SV> = params.iter().map(|p| SV::Integer(*p)).collect();
        let theirs: Vec<i64> = st.query_map(rusqlite::params_from_iter(ps), |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(ours, theirs, "{sql}");
    }
}
