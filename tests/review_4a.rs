//! Review step 4a (Fable 5.2, 2026-11-30: values and functions): each difference it confirmed
//! against SQLite 3.54.1, here so it stays fixed.

mod common;
use common::Pair;

fn all(name: &str, setup: &str, queries: &[&str]) {
    let p = Pair::new(name);
    if !setup.is_empty() {
        p.run(setup);
    }
    for q in queries {
        p.same(q);
    }
    p.finish();
}

#[test]
fn unary_plus_drops_affinity() {
    all("r4a-plus", "CREATE TABLE t(a INTEGER, b TEXT); INSERT INTO t VALUES (1, '1'), (2, ' 2')", &[
        "SELECT +a = +b, +a = b, +b = 1, a = +b FROM t ORDER BY a",
    ]);
}

#[test]
fn is_true_and_is_false() {
    all("r4a-istrue", "CREATE TABLE t(x); INSERT INTO t VALUES (2), (0.5), ('a'), (0), (NULL), ('1x')", &[
        "SELECT 2 IS TRUE, 0.5 IS TRUE, 'a' IS FALSE, 2 IS NOT TRUE, NULL IS TRUE, NULL IS NOT FALSE",
        "SELECT x, x IS TRUE, x IS FALSE, x IS NOT TRUE, x IS NOT FALSE FROM t ORDER BY rowid",
    ]);
}

#[test]
fn sums_with_infinities() {
    all("r4a-inf", "", &[
        "SELECT sum(x), total(x), avg(x) FROM (SELECT 1e308 x UNION ALL SELECT 1e308)",
        "SELECT sum(x), total(x), avg(x) FROM (SELECT 1e999 x UNION ALL SELECT 1)",
        "SELECT sum(x), total(x), avg(x) FROM (SELECT 1e999 x UNION ALL SELECT -1e999)",
        "SELECT 1e999 - 1e999, typeof(1e999 - 1e999), 1e999 * 0",
    ]);
}

#[test]
fn scalar_details() {
    all("r4a-scalar", "", &[
        "SELECT min(1, 1.0), typeof(min(1, 1.0)), max(1, 1.0), typeof(max(1, 1.0)), min(2.0, 2), typeof(min(2.0, 2))",
        "SELECT hex(char(-1)), hex(char(1114112)), hex(char(NULL)), hex(char(65, NULL, 66))",
        "SELECT hex(unhex('4-142', '-')), hex(unhex('41', '41')), hex(unhex('4142', '4')), hex(unhex('41 42', ' ')), hex(unhex('4 1', ' '))",
        "SELECT quote(1e999), quote(-1e999), quote(1e308)",
        "SELECT abs(-0.0), round(-0.4), round(-0.0), abs(0.0)",
        "SELECT unicode(x'80'), unicode(x'41'), unicode(''), unicode(x'C3A9'), unicode(x'E0B881'), unicode(x'C080'), unicode(x'EDA080'), unicode(x'F0')",
    ]);
    // A UTF-16 surrogate: SQLite makes bytes no UTF-8 text holds (EDA080); refused here.
    let db = phai_sql::Database::in_memory().unwrap();
    assert!(db.query("SELECT char(55296)", &[]).unwrap_err().to_string().contains("surrogate"));
    let p = Pair::new("r4a-zeroblob");
    p.run("CREATE TABLE t(a)");
    p.run("INSERT INTO t VALUES (zeroblob(1000000001))");
    p.finish();
}

#[test]
fn argument_counts() {
    all("r4a-args", "CREATE TABLE t(x); INSERT INTO t VALUES (1), (2)", &[
        "SELECT iif(1, 2), iif(0, 2), iif(0, 1, 1, 2, 3), iif(0, 1, 0, 2, 3), iif(0, 1, 0, 2)",
    ]);
    let p = Pair::new("r4a-arity");
    p.run("CREATE TABLE t(x)");
    for q in ["SELECT sum() FROM t", "SELECT count(1, 2) FROM t", "SELECT group_concat() FROM t", "SELECT string_agg(x) FROM t", "SELECT avg(1, 2) FROM t"] {
        p.run(q);
    }
    p.finish();
}

#[test]
fn literals_and_conversions() {
    all("r4a-conv", "", &[
        "SELECT 1_000, 1_000.5, 0x1_0, 1e1_0",
        "SELECT cast('1e18' AS NUMERIC), typeof(cast('1e18' AS NUMERIC)), cast('2251799813685248.0' AS NUMERIC), typeof(cast('2251799813685248.0' AS NUMERIC))",
        "SELECT cast('1125899906842624.0' AS NUMERIC), typeof(cast('1125899906842624.0' AS NUMERIC)), cast('3.0' AS NUMERIC), typeof(cast('3.0' AS NUMERIC))",
    ]);
    let p = Pair::new("r4a-hex");
    p.run("CREATE TABLE t(a)");
    p.run("SELECT -0x8000000000000000");
    p.finish();
}
