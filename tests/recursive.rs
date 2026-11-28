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
