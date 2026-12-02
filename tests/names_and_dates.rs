//! Keywords SQLite lets stand for names (parse.y's %fallback ID: nulls, desc, end, offset,
//! like ...), and timediff(), compared with SQLite.

mod common;
use common::Pair;

#[test]
fn keywords_as_names() {
    let p = Pair::new("names-keywords");
    p.run("CREATE TABLE nulls(u); INSERT INTO nulls VALUES (1)");
    p.same("SELECT u FROM nulls");
    p.run("CREATE TABLE end(x); INSERT INTO end VALUES (2)");
    p.same("SELECT end.x FROM end");
    p.run("CREATE TABLE t(desc, asc, end, offset, nulls, first, last, row, key, like, glob)");
    p.run("INSERT INTO t VALUES (1, 2, 3, 4, 5, 6, 7, 8, 9, 'x', 'y')");
    p.run("CREATE INDEX desc ON t(asc); CREATE INDEX offset ON t(end DESC)");
    for q in [
        "SELECT desc, asc, end, offset, nulls, first, last, row, key, like, glob FROM t",
        "SELECT desc desc, end end, offset offset, nulls nulls FROM t",
        "SELECT * FROM t desc",
        "SELECT desc.asc FROM t desc",
        "SELECT asc FROM t ORDER BY asc desc nulls last LIMIT 1 OFFSET 0",
        "SELECT CASE WHEN desc THEN 1 END end FROM t",
        "SELECT like like 'x', glob glob 'y' FROM t",
        "SELECT max(end) OVER (ORDER BY desc desc nulls first) FROM t",
        "SELECT asc FROM t WHERE asc IN (SELECT asc FROM t ORDER BY asc desc)",
    ] {
        p.same(q);
    }
    p.run("SELECT a like FROM t");
    p.same_by_sqlite("SELECT name FROM sqlite_schema");
    p.finish();
}

#[test]
fn timediff() {
    let p = Pair::new("names-timediff");
    p.run("CREATE TABLE z(a)");
    p.same("SELECT timediff('2026-12-02', '2025-01-31'), timediff('2025-01-31', '2026-12-02'), timediff('2024-03-01', '2024-02-29 13:45:10.25'), timediff('2000-01-01', '2000-01-01'), timediff(NULL, '2020-01-01'), timediff('x', '2020-01-01')");
    p.same("SELECT timediff('2020-01-01 00:00:00', '2019-12-31 23:59:59.999'), timediff(2460000.5, 2450000.25), timediff('-4713-11-24 12:00:00', '2000-01-01')");
    p.run("SELECT timediff('2020-01-01')");
    p.run("SELECT timediff('2020-01-01', '2020-01-01', 'x')");
    // A sweep: month ends, leap years, both signs; and datetime(B, timediff(A, B)) is A.
    let days = ["2023-01-31", "2023-02-28", "2024-02-29", "2024-03-01", "2024-03-31", "2024-12-31 23:59:59.5", "1999-07-15 08:30:00", "2000-02-29 12:00:00", "1970-01-01", "2038-01-19 03:14:07"];
    for a in days {
        for b in days {
            p.same(&format!("SELECT timediff('{a}', '{b}'), datetime('{b}', timediff('{a}', '{b}'))"));
        }
    }
    p.finish();
}
