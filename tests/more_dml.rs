//! CREATE TABLE ... AS SELECT, UPDATE ... FROM, and OR FAIL / OR ROLLBACK, against SQLite.

mod common;
use common::Pair;

const SCHEMA: &str = "SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name";

#[test]
fn create_table_as_select() {
    let p = Pair::new("ctas");
    p.run("CREATE TABLE src(id INTEGER PRIMARY KEY, name TEXT, price REAL, qty INT, note, n NUMERIC)");
    p.run("INSERT INTO src VALUES (1, 'a', 1.5, 2, x'00', '1.0'), (2, 'b', 2.5, 3, NULL, 7), (3, 'c', NULL, NULL, 'x', 'y')");
    p.run("CREATE TABLE copy AS SELECT * FROM src");
    p.run("CREATE TABLE sums AS SELECT name, price * qty AS total, CAST(qty AS TEXT) AS q, 1 AS one, 'k' AS k, upper(name) FROM src WHERE id < 3");
    p.run("CREATE TABLE dup AS SELECT name, name, id AS \"select\", id AS \"with space\" FROM src");
    p.run("CREATE TABLE a_rather_long_table_name AS SELECT id AS first_column, name AS second_column, price AS third_column FROM src");
    p.run("CREATE TABLE empty AS SELECT * FROM src WHERE 0");
    p.run("CREATE TABLE copy AS SELECT 1");
    p.run("CREATE TABLE IF NOT EXISTS copy AS SELECT 1");
    p.same_by_sqlite(SCHEMA);
    for t in ["copy", "sums", "dup", "a_rather_long_table_name", "empty"] {
        p.same(&format!("SELECT rowid, * FROM {t} ORDER BY rowid"));
    }
    p.finish();
}

#[test]
fn update_from() {
    let p = Pair::new("update-from");
    p.run("CREATE TABLE inventory(item TEXT PRIMARY KEY, qty INT)");
    p.run("CREATE TABLE sales(item TEXT, sold INT)");
    p.run("INSERT INTO inventory VALUES ('apple', 10), ('pear', 5), ('plum', 3)");
    p.run("INSERT INTO sales VALUES ('apple', 2), ('pear', 1)");
    p.run("UPDATE inventory SET qty = qty - sales.sold FROM sales WHERE inventory.item = sales.item");
    p.same("SELECT * FROM inventory ORDER BY item");
    p.run("CREATE TABLE price(item TEXT, p REAL)");
    p.run("INSERT INTO price VALUES ('apple', 1.25), ('plum', 9)");
    p.run("UPDATE inventory SET qty = qty * 10 FROM sales, price WHERE inventory.item = sales.item AND price.item = sales.item");
    p.run("UPDATE inventory SET qty = 0 FROM (SELECT item FROM price WHERE p > 5) AS dear WHERE dear.item = inventory.item");
    p.same("SELECT * FROM inventory ORDER BY item");
    p.finish();
}

#[test]
fn or_fail_and_or_rollback() {
    let p = Pair::new("or-fail");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT UNIQUE NOT NULL)");
    p.run("INSERT INTO t VALUES (1, 'a'), (5, 'e')");
    // FAIL: the rows before the one that fails stay.
    p.run("INSERT OR FAIL INTO t VALUES (2, 'b'), (3, 'c'), (4, 'a'), (6, 'f')");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("BEGIN");
    p.run("INSERT INTO t VALUES (7, 'g')");
    p.run("UPDATE OR FAIL t SET v = v || 'x' WHERE id IN (2, 3)");
    p.run("UPDATE OR FAIL t SET v = 'e' WHERE id >= 6");
    p.run("COMMIT");
    p.same("SELECT * FROM t ORDER BY id");
    // ROLLBACK: the whole transaction goes.
    p.run("BEGIN");
    p.run("INSERT INTO t VALUES (8, 'h')");
    p.run("INSERT OR ROLLBACK INTO t VALUES (9, NULL)");
    p.run("COMMIT");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("INSERT OR ROLLBACK INTO t VALUES (10, 'j'), (11, 'a')");
    p.same("SELECT * FROM t ORDER BY id");
    p.finish();
}

/// DELETE without WHERE empties the table and its indexes at once (SQLite's truncate
/// optimization): the count it gives, the file, and a power cut at each of its writes.
#[test]
fn delete_without_where() {
    let p = Pair::new("truncate");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k); CREATE UNIQUE INDEX t_kv ON t(k, id)");
    p.run("INSERT INTO t(k, v) VALUES ('ก', zeroblob(5000)), ('ข', x'01')");
    for _ in 0..10 {
        p.run("INSERT INTO t(k, v) SELECT k || id, v FROM t");
    }
    let n = p.db.execute("DELETE FROM t", &[]).unwrap();
    let m = p.c.execute("DELETE FROM t", []).unwrap();
    assert_eq!(n, m);
    p.same("SELECT count(*) FROM t");
    p.run("INSERT INTO t(k) VALUES ('again')");
    p.same("SELECT * FROM t");
    p.finish();

    // A power cut at each write: the rows all there, or none.
    let base = common::temp("truncate-crash-base");
    {
        let db = phai_sql::Database::create(&base).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k)", &[]).unwrap();
        for i in 0..200 {
            db.execute("INSERT INTO t(k, v) VALUES (?, zeroblob(?))", &[phai_sql::Value::Text(format!("ค{i}")), phai_sql::Value::Integer(i * 37 % 3000)]).unwrap();
        }
    }
    let before = common::contents(&base);
    let mut cut_at = 0u64;
    loop {
        let f = common::temp("truncate-crash-run");
        std::fs::copy(&base, &f).unwrap();
        let db = phai_sql::Database::open_writable(&f).unwrap();
        phai_sql::testing::crash_after(Some(cut_at));
        let r = db.execute("DELETE FROM t", &[]);
        let crashed = phai_sql::testing::has_crashed();
        phai_sql::testing::crash_after(None);
        drop(db);
        common::integrity(&f);
        let got = common::contents(&f);
        if !crashed {
            assert_eq!(r.unwrap(), 200);
            assert_eq!(got, vec!["table t".to_string()]);
            break;
        }
        assert!(got == before || got == vec!["table t".to_string()], "cut at write {cut_at}");
        cut_at += 1;
    }
    assert!(cut_at > 3);
}

/// 'localtime' and 'utc' against SQLite on this computer (the same time zone for both), over
/// years in and out of 1970 to 2037, and repeated.
#[test]
fn localtime_and_utc() {
    let p = Pair::new("tz");
    for d in ["2026-11-28 10:30:45.123", "1970-01-01 00:00:00", "2000-02-29 23:59:59", "1900-03-01 12:00", "2100-12-31 23:00", "1066-10-14 09:00", "2038-06-01 00:00", "2026-03-29 02:30", "2026-10-25 02:30"] {
        p.same(&format!("SELECT datetime('{d}', 'localtime'), datetime('{d}', 'utc'), datetime('{d}', 'localtime', 'utc'), datetime('{d}', 'utc', 'localtime')"));
        p.same(&format!("SELECT datetime('{d}', 'localtime', 'localtime'), datetime('{d}', 'utc', 'utc'), strftime('%Y-%m-%d %H:%M:%f', '{d}', 'localtime'), julianday('{d}', 'utc')"));
    }
    p.same("SELECT datetime(1700000000, 'unixepoch', 'localtime'), date('2026-01-01', 'localtime', 'start of month'), time('12:00', 'utc')");
    p.finish();
}

/// BETWEEN on an indexed column and rowid IN (...) steer seeks now; the answers must stay
/// SQLite's.
#[test]
fn between_and_rowid_in() {
    let p = Pair::new("seeks");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, n INT, s TEXT COLLATE NOCASE, r REAL)");
    p.run("CREATE INDEX t_n ON t(n); CREATE INDEX t_s ON t(s); CREATE INDEX t_r ON t(r DESC)");
    p.run("INSERT INTO t(n, s, r) VALUES (5, 'b', 1.5), (1, 'A', 2.5), (9, 'c', NULL), (NULL, 'B', 0.5), (5, 'a', 9), (3, NULL, 4.25), (7, 'ข', 3)");
    for _ in 0..5 {
        p.run("INSERT INTO t(n, s, r) SELECT n + id, s || id, r * 2 FROM t");
    }
    for q in [
        "SELECT id FROM t WHERE n BETWEEN 3 AND 7 ORDER BY id",
        "SELECT id FROM t WHERE n BETWEEN '3' AND 7.5 ORDER BY id",
        "SELECT id FROM t WHERE n NOT BETWEEN 3 AND 7 ORDER BY id",
        "SELECT id FROM t WHERE n BETWEEN 7 AND 3 ORDER BY id",
        "SELECT id FROM t WHERE n BETWEEN NULL AND 7 ORDER BY id",
        "SELECT id FROM t WHERE n BETWEEN 3 AND 20 AND n > 5 ORDER BY id",
        "SELECT id FROM t WHERE s BETWEEN 'a' AND 'b' ORDER BY id",
        "SELECT id FROM t WHERE s BETWEEN 'a' AND 'b' COLLATE BINARY ORDER BY id",
        "SELECT id FROM t WHERE r BETWEEN 1 AND 5 ORDER BY id",
        "SELECT id FROM t WHERE id IN (3, 1, 3, 99, -1, '2', 2.0, NULL) ORDER BY id",
        "SELECT id FROM t WHERE rowid IN (5, 6) AND n > 0 ORDER BY id",
        "SELECT id FROM t WHERE id NOT IN (1, 2, 3) AND id < 8 ORDER BY id",
        "SELECT a.id, b.id FROM t AS a JOIN t AS b ON b.id IN (a.id, a.id + 1) WHERE a.id < 5 ORDER BY 1, 2",
        "SELECT count(*) FROM t WHERE n BETWEEN 1 AND 1000 AND id IN (SELECT id FROM t WHERE r > 2)",
    ] {
        p.same(q);
    }
    p.finish();
}

/// SQLite's math functions (lang_mathfunc.html), checked against what that page defines: the
/// SQLite builds here (rusqlite's, and DB Browser's SQLCipher) leave them out
/// (SQLITE_ENABLE_MATH_FUNCTIONS), so there is no SQLite to compare with.
#[test]
fn math_functions() {
    let db = phai_sql::Database::in_memory().unwrap();
    let one = |sql: &str| db.query(&format!("SELECT {sql}"), &[]).unwrap().rows.remove(0).remove(0);
    use phai_sql::Value::{Integer as I, Null, Real as R, Text as T};
    let cases: Vec<(&str, phai_sql::Value)> = vec![
        ("sqrt(16)", R(4.0)), ("sqrt(-1)", Null), ("sqrt('9')", R(3.0)), ("sqrt('abc')", Null), ("sqrt(NULL)", Null),
        ("ceil(2.5)", R(3.0)), ("ceiling(-2.5)", R(-2.0)), ("ceil(2)", I(2)), ("floor(-2.5)", R(-3.0)), ("floor('7')", I(7)), ("trunc(-2.7)", R(-2.0)), ("trunc(5)", I(5)),
        ("log(100)", R(2.0)), ("log10(1000)", R(3.0)), ("log2(8)", R(3.0)), ("ln(1)", R(0.0)), ("log(2, 8)", R(3.0)), ("ln(0)", Null), ("log(-1)", Null), ("log(1, 5)", Null),
        ("exp(0)", R(1.0)), ("pow(2, 10)", R(1024.0)), ("power(9, 0.5)", R(3.0)), ("mod(7, 3)", R(1.0)), ("mod(-7, 3)", R(-1.0)), ("mod(7.5, 2)", R(1.5)), ("mod(5, 0)", Null),
        ("degrees(pi())", R(180.0)), ("radians(180) = pi()", I(1)), ("cos(0)", R(1.0)), ("sin(0)", R(0.0)), ("atan2(0, 1)", R(0.0)), ("acos(2)", Null), ("asin(1) * 2 = pi()", I(1)),
        ("tanh(0)", R(0.0)), ("atanh(2)", Null), ("acosh(1)", R(0.0)), ("typeof(pi())", T("real".into())),
    ];
    for (sql, want) in cases {
        assert_eq!(one(sql), want, "{sql}");
    }
    assert!((as_real(one("pi()")) - std::f64::consts::PI).abs() < 1e-15);
    for bad in ["sqrt(1, 2)", "pi(1)", "atan2(1)", "log(1, 2, 3)"] {
        assert!(db.query(&format!("SELECT {bad}"), &[]).is_err(), "{bad}");
    }
}

fn as_real(v: phai_sql::Value) -> f64 {
    match v {
        phai_sql::Value::Real(r) => r,
        _ => f64::NAN,
    }
}

/// Generated columns, STORED and VIRTUAL (gencol.html), against SQLite: read, written,
/// indexed, checked, and their errors.
#[test]
fn generated_columns() {
    let p = Pair::new("gencol");
    p.run("CREATE TABLE item(id INTEGER PRIMARY KEY, price REAL, qty INT, total REAL GENERATED ALWAYS AS (price * qty) STORED, label TEXT AS (upper(name) || ':' || qty), name TEXT, big INT AS (total > 100) VIRTUAL CHECK (big IN (0, 1)))");
    p.run("CREATE INDEX item_total ON item(total)");
    p.run("CREATE INDEX item_label ON item(label)");
    p.run("INSERT INTO item(price, qty, name) VALUES (2.5, 4, 'pen'), (50, 3, 'ink'), (1, NULL, 'x')");
    p.run("INSERT INTO item VALUES (NULL, 9, 9, 'ข้าว')");
    p.same("SELECT * FROM item ORDER BY id");
    p.same("SELECT id, label FROM item WHERE big = 1");
    p.same("SELECT id FROM item WHERE total > 5 ORDER BY total");
    p.same("SELECT label FROM item WHERE label LIKE 'INK%'");
    p.run("UPDATE item SET qty = qty + 1 WHERE price > 2");
    p.run("UPDATE item SET name = 'pencil' WHERE id = 1");
    p.same("SELECT * FROM item ORDER BY id");
    p.same("SELECT id FROM item WHERE label = 'PENCIL:5'");
    p.run("DELETE FROM item WHERE big = 1");
    // Generated columns can't be given values.
    p.run("INSERT INTO item(price, qty, total) VALUES (1, 1, 5)");
    p.run("UPDATE item SET label = 'no'");
    p.run("INSERT INTO item VALUES (NULL, 1, 1, 'a', 'b')");
    p.same("SELECT * FROM item ORDER BY id");
    p.same("PRAGMA table_xinfo(item)");
    p.finish();
}

/// A CHECK's error names the constraint when it has a name (on the column or the table), else
/// gives its expression, as SQLite's message does.
#[test]
fn check_constraint_names_in_errors() {
    let p = Pair::new("check-names");
    p.run("CREATE TABLE t(a TEXT CONSTRAINT \"len a\" CHECK (length(a) <= 3), b INT CHECK (b > 0), c INT, CONSTRAINT c_pos CHECK (c >= 0))");
    p.run("INSERT INTO t VALUES ('abcd', 1, 0)");
    p.run("INSERT INTO t VALUES ('ab', 0, 0)");
    p.run("INSERT INTO t VALUES ('ab', 1, -1)");
    p.run("INSERT INTO t VALUES ('ab', 1, 1)");
    p.same("SELECT * FROM t");
    p.finish();
}

