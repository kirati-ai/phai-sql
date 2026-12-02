//! WITH RECURSIVE (sqlite.org/lang_with.html), against SQLite.

mod common;
use common::Pair;

#[test]
fn counting_and_computing() {
    let p = Pair::new("rec-count");
    p.same("WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 10) SELECT x FROM c");
    p.same("WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT 7) SELECT sum(x), count(*) FROM c");
    p.same("WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT 5 OFFSET 3) SELECT x FROM c");
    p.same("WITH RECURSIVE f(n, v) AS (SELECT 1, 1 UNION ALL SELECT n + 1, v * (n + 1) FROM f WHERE n < 12) SELECT n, v FROM f");
    p.same("WITH RECURSIVE fib(a, b) AS (SELECT 0, 1 UNION ALL SELECT b, a + b FROM fib WHERE a < 1000) SELECT group_concat(a, ',') FROM fib");
    // A string built up, and dates.
    p.same("WITH RECURSIVE s(i, t) AS (SELECT 1, 'ก' UNION ALL SELECT i + 1, t || 'ข' FROM s WHERE i < 5) SELECT * FROM s");
    p.same("WITH RECURSIVE d(day) AS (SELECT date('2026-01-28') UNION ALL SELECT date(day, '+1 day') FROM d WHERE day < '2026-02-03') SELECT day FROM d");
    // A plain CTE beside a recursive one, and the CTE used twice.
    p.same("WITH RECURSIVE base(n) AS (SELECT 3), c(x) AS (SELECT n FROM base UNION ALL SELECT x - 1 FROM c WHERE x > 0) SELECT a.x, b.x FROM c AS a JOIN c AS b ON a.x = b.x + 1 ORDER BY 1");
    p.finish();
}

#[test]
fn walking_trees_and_graphs() {
    let p = Pair::new("rec-tree");
    p.run("CREATE TABLE org(name TEXT PRIMARY KEY, boss TEXT)");
    p.run("INSERT INTO org VALUES ('Alice', NULL), ('Bob', 'Alice'), ('Cindy', 'Alice'), ('Dave', 'Bob'), ('Emma', 'Bob'), ('Fred', 'Cindy'), ('Gail', 'Fred')");
    p.same("WITH RECURSIVE under_alice(name, level) AS (SELECT 'Alice', 0 UNION ALL SELECT org.name, under_alice.level + 1 FROM org JOIN under_alice ON org.boss = under_alice.name) SELECT name, level FROM under_alice");
    p.same("WITH RECURSIVE up(name) AS (SELECT 'Gail' UNION ALL SELECT org.boss FROM org, up WHERE org.name = up.name AND org.boss IS NOT NULL) SELECT group_concat(name, ' > ') FROM up");
    // A graph with a cycle: UNION stops it.
    p.run("CREATE TABLE edge(a INT, b INT)");
    p.run("INSERT INTO edge VALUES (1, 2), (2, 3), (3, 1), (3, 4), (5, 6)");
    p.same("WITH RECURSIVE reach(n) AS (SELECT 1 UNION SELECT edge.b FROM edge JOIN reach ON edge.a = reach.n) SELECT n FROM reach ORDER BY n");
    // Two recursive parts.
    p.same("WITH RECURSIVE both_ways(n) AS (SELECT 3 UNION SELECT b FROM edge, both_ways WHERE a = n UNION SELECT a FROM edge, both_ways WHERE b = n) SELECT n FROM both_ways ORDER BY n");
    // In an INSERT and an UPDATE.
    p.run("CREATE TABLE nums(x)");
    p.run("INSERT INTO nums WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 100) SELECT x FROM c");
    p.run("UPDATE nums SET x = -x WHERE x IN (WITH RECURSIVE c(y) AS (SELECT 2 UNION ALL SELECT y * 2 FROM c WHERE y < 64) SELECT y FROM c)");
    p.same("SELECT count(*), sum(x) FROM nums");
    // Errors.
    p.run("WITH RECURSIVE c(x) AS (SELECT x FROM c) SELECT * FROM c");
    p.finish();
}

/// A recursive CTE with no end of its own, read by a query with a LIMIT: SQLite runs the CTE as
/// a co-routine of the query, so the LIMIT ends it. phai-sql streams the CTE's rows when it is
/// the query's outermost loop (it used to make every row first, and never returned).
#[test]
fn the_query_limit_ends_an_endless_cte() {
    let p = Pair::new("rec-limit");
    // A time limit turns a hang into a failure.
    p.db.set_time_limit(Some(std::time::Duration::from_secs(10)));
    p.run("CREATE TABLE t(a); INSERT INTO t VALUES(1),(2),(3)");
    let n = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n)";
    p.same(&format!("{n} SELECT x FROM n LIMIT 5"));
    p.same(&format!("{n} SELECT x FROM n WHERE x % 3 = 0 LIMIT 4 OFFSET 1"));
    p.same(&format!("{n} SELECT x * 2 AS y FROM n WHERE x > 10 LIMIT 3"));
    p.same(&format!("{n} SELECT x, t.a FROM n, t LIMIT 7"));
    p.same(&format!("{n} SELECT x FROM n LIMIT 0"));
    // A correlated subquery reading the CTE: each run stops at its own LIMIT.
    p.same(&format!("{n} SELECT a, (SELECT x FROM n WHERE x > a * 10 LIMIT 1) FROM t"));
    // (Not EXISTS (SELECT ... FROM n ...): SQLite makes the whole CTE there and never ends.)
    // The CTE's own LIMIT and the query's together; UNION; dates.
    p.same("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n LIMIT 6) SELECT x FROM n LIMIT 2");
    p.same("WITH RECURSIVE n(x) AS (SELECT 1 UNION SELECT x % 4 + 1 FROM n) SELECT x FROM n");
    p.same("WITH RECURSIVE d(day) AS (SELECT '2026-12-30' UNION ALL SELECT date(day, '+1 day') FROM d) SELECT day FROM d LIMIT 4");
    // Read whole, as before: an aggregate, a sort, the CTE on the inner side of a join.
    p.same("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 50) SELECT sum(x), count(*) FROM n");
    p.same("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 8) SELECT x FROM n ORDER BY x DESC LIMIT 3");
    p.same("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 4) SELECT a, x FROM t LEFT JOIN n ON n.x = t.a + 1 ORDER BY a");
    // The rows go into a table: all of them made before the first is written.
    p.run("CREATE TABLE u(x); WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) INSERT INTO u SELECT x FROM n LIMIT 100");
    p.same("SELECT count(*), sum(x) FROM u");
    p.finish();
}
