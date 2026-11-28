//! Window functions (sqlite.org/windowfunctions.html), against SQLite.

mod common;
use common::Pair;

fn setup(p: &Pair) {
    p.run("CREATE TABLE s(id INTEGER PRIMARY KEY, dept TEXT, name TEXT, pay INT, born REAL)");
    let rows = [
        ("a", "ann", Some(10), 1.5),
        ("a", "bob", Some(20), 2.0),
        ("a", "cat", Some(20), 2.5),
        ("a", "dan", None, 3.0),
        ("b", "eve", Some(5), 1.0),
        ("b", "fay", Some(7), 1.25),
        ("b", "gus", Some(7), 4.0),
        ("b", "hal", Some(30), 4.5),
        ("c", "ivy", Some(1), 0.5),
        (" ", "jon", Some(-3), 9.0),
    ];
    for (d, n, pay, b) in rows {
        let pay = pay.map_or("NULL".to_string(), |x: i32| x.to_string());
        p.run(&format!("INSERT INTO s(dept, name, pay, born) VALUES ('{d}', '{n}', {pay}, {b})"));
    }
}

#[test]
fn ranking_functions() {
    let p = Pair::new("win-rank");
    setup(&p);
    p.same("SELECT name, row_number() OVER (ORDER BY pay, name) FROM s ORDER BY name");
    p.same("SELECT name, rank() OVER (ORDER BY pay), dense_rank() OVER (ORDER BY pay) FROM s ORDER BY name");
    p.same("SELECT name, rank() OVER (PARTITION BY dept ORDER BY pay DESC) AS r FROM s ORDER BY dept, r, name");
    p.same("SELECT name, percent_rank() OVER (PARTITION BY dept ORDER BY pay), cume_dist() OVER (PARTITION BY dept ORDER BY pay) FROM s ORDER BY name");
    for k in [1, 2, 3, 4, 7, 20] {
        p.same(&format!("SELECT name, ntile({k}) OVER (ORDER BY name) FROM s ORDER BY name"));
    }
    p.same("SELECT name, ntile(2) OVER (PARTITION BY dept ORDER BY name) FROM s ORDER BY name");
    p.same("SELECT row_number() OVER () FROM s");
    p.same("SELECT name, pay, row_number() OVER (ORDER BY pay NULLS LAST, name) FROM s ORDER BY 3");
    p.same("SELECT name, rank() OVER (ORDER BY pay DESC NULLS FIRST) FROM s ORDER BY name");
    p.finish();
}

#[test]
fn value_functions() {
    let p = Pair::new("win-value");
    setup(&p);
    p.same("SELECT name, lag(pay) OVER (ORDER BY name), lead(pay) OVER (ORDER BY name) FROM s ORDER BY name");
    p.same("SELECT name, lag(pay, 2, -1) OVER (PARTITION BY dept ORDER BY name), lead(name, 3, 'none') OVER (PARTITION BY dept ORDER BY name) FROM s ORDER BY name");
    p.same("SELECT name, first_value(name) OVER (PARTITION BY dept ORDER BY pay), last_value(name) OVER (PARTITION BY dept ORDER BY pay) FROM s ORDER BY name");
    p.same("SELECT name, last_value(name) OVER (PARTITION BY dept ORDER BY name ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, nth_value(name, 2) OVER (ORDER BY name), nth_value(pay, 3) OVER (PARTITION BY dept) FROM s ORDER BY name");
    p.finish();
}

#[test]
fn aggregates_over_frames() {
    let p = Pair::new("win-agg");
    setup(&p);
    p.same("SELECT name, sum(pay) OVER (ORDER BY name) FROM s ORDER BY name");
    p.same("SELECT name, sum(pay) OVER (PARTITION BY dept), count(*) OVER (PARTITION BY dept), avg(pay) OVER (PARTITION BY dept) FROM s ORDER BY name");
    p.same("SELECT name, sum(pay) OVER (ORDER BY pay) FROM s ORDER BY name");
    p.same("SELECT name, total(pay) OVER (ORDER BY name ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, count(pay) OVER (ORDER BY name ROWS 2 PRECEDING) FROM s ORDER BY name");
    p.same("SELECT name, max(pay) OVER (ORDER BY name ROWS BETWEEN CURRENT ROW AND 2 FOLLOWING), min(pay) OVER (ORDER BY name ROWS BETWEEN 2 FOLLOWING AND 4 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, sum(pay) OVER (ORDER BY pay RANGE BETWEEN 5 PRECEDING AND 5 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, sum(pay) OVER (ORDER BY pay DESC RANGE BETWEEN 3 PRECEDING AND CURRENT ROW) FROM s ORDER BY name");
    p.same("SELECT name, count(*) OVER (ORDER BY born RANGE BETWEEN 0.5 PRECEDING AND 0.5 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, sum(pay) OVER (ORDER BY pay GROUPS BETWEEN 1 PRECEDING AND 1 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, group_concat(name, '-') OVER (ORDER BY pay GROUPS BETWEEN CURRENT ROW AND UNBOUNDED FOLLOWING) FROM s ORDER BY name");
    for ex in ["NO OTHERS", "CURRENT ROW", "GROUP", "TIES"] {
        p.same(&format!("SELECT name, group_concat(name, ',') OVER (ORDER BY pay ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING EXCLUDE {ex}) FROM s ORDER BY name"));
        p.same(&format!("SELECT name, sum(pay) OVER (ORDER BY pay RANGE BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW EXCLUDE {ex}) FROM s ORDER BY name"));
    }
    p.same("SELECT name, count(*) FILTER (WHERE pay > 6) OVER (PARTITION BY dept), sum(pay) FILTER (WHERE name <> 'bob') OVER (ORDER BY name) FROM s ORDER BY name");
    p.run("SELECT name, count(DISTINCT pay) OVER (PARTITION BY dept) FROM s ORDER BY name");
    p.finish();
}

#[test]
fn windows_with_the_rest_of_select() {
    let p = Pair::new("win-select");
    setup(&p);
    // Named windows, and one built on another.
    p.same("SELECT name, sum(pay) OVER w, rank() OVER w FROM s WINDOW w AS (PARTITION BY dept ORDER BY pay) ORDER BY name");
    p.same("SELECT name, sum(pay) OVER (w ORDER BY name) FROM s WINDOW w AS (PARTITION BY dept) ORDER BY name");
    p.same("SELECT name, row_number() OVER w FROM s WINDOW v AS (ORDER BY pay), w AS (v) ORDER BY name");
    // After GROUP BY: windows over the groups.
    p.same("SELECT dept, sum(pay), rank() OVER (ORDER BY sum(pay) DESC) FROM s GROUP BY dept ORDER BY dept");
    p.same("SELECT dept, count(*) AS n, sum(count(*)) OVER () FROM s GROUP BY dept HAVING n > 1 ORDER BY dept");
    // Expressions around and inside windows; WHERE before, ORDER BY / LIMIT after.
    p.same("SELECT name, pay - avg(pay) OVER (PARTITION BY dept), 100 * row_number() OVER (ORDER BY name) + 1 FROM s WHERE pay IS NOT NULL ORDER BY name");
    p.same("SELECT name FROM s ORDER BY row_number() OVER (ORDER BY pay DESC, name) LIMIT 4");
    p.same("SELECT name, row_number() OVER (ORDER BY name) AS r FROM s ORDER BY r DESC LIMIT 3 OFFSET 1");
    p.same("SELECT DISTINCT dept, count(*) OVER (PARTITION BY dept) FROM s ORDER BY 1");
    p.same("SELECT *, row_number() OVER (ORDER BY id DESC) FROM s ORDER BY id");
    p.same("SELECT x.name, row_number() OVER (ORDER BY x.pay, x.name) FROM s AS x JOIN s AS y ON y.id = x.id + 1 ORDER BY 1");
    p.same("SELECT r FROM (SELECT row_number() OVER (ORDER BY name) AS r, name FROM s) WHERE r % 3 = 0");
    p.same("WITH t AS (SELECT dept, pay FROM s WHERE pay > 0) SELECT dept, pay, sum(pay) OVER (PARTITION BY dept ORDER BY pay) FROM t ORDER BY 1, 2");
    p.same("SELECT name, (SELECT count(*) FROM s AS z WHERE z.dept = s.dept), rank() OVER (ORDER BY dept) FROM s ORDER BY name");
    // A FILTER on a plain aggregate.
    p.same("SELECT dept, count(*) FILTER (WHERE pay > 6), sum(pay) FILTER (WHERE name < 'f') FROM s GROUP BY dept ORDER BY dept");
    // Errors, as SQLite gives them.
    for q in [
        "SELECT row_number() FROM s",
        "SELECT name FROM s WHERE row_number() OVER () > 1",
        "SELECT sum(pay) OVER nosuch FROM s",
        "SELECT ntile(0) OVER (ORDER BY name) FROM s",
        "SELECT sum(pay) OVER (ORDER BY pay RANGE 1 PRECEDING) FROM s",
        "SELECT sum(pay) OVER (ORDER BY pay, name RANGE 1 PRECEDING) FROM s",
        "SELECT sum(pay) OVER (ROWS BETWEEN 1 FOLLOWING AND CURRENT ROW) FROM s",
        "SELECT sum(pay) OVER (w PARTITION BY dept) FROM s WINDOW w AS (ORDER BY pay)",
    ] {
        p.run(q);
    }
    // Column names as SQLite gives them.
    let ours = p.db.query("SELECT name, rank() OVER (ORDER BY pay) AS r, sum(pay) OVER () FROM s", &[]).unwrap().columns;
    let st = p.c.prepare("SELECT name, rank() OVER (ORDER BY pay) AS r, sum(pay) OVER () FROM s").unwrap();
    let theirs: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    assert_eq!(theirs, ours);
    drop(st);
    p.finish();
}

#[test]
fn windows_in_views_and_corners() {
    let p = Pair::new("win-corner");
    setup(&p);
    p.run("CREATE VIEW ranked AS SELECT dept, name, rank() OVER (PARTITION BY dept ORDER BY pay DESC) AS r FROM s");
    p.same("SELECT dept, name FROM ranked WHERE r = 1 ORDER BY dept, name");
    p.run("CREATE TABLE e(x)");
    p.same("SELECT x, row_number() OVER (), sum(x) OVER () FROM e");
    p.same("SELECT count(*) OVER () FROM s LIMIT 1");
    p.same("SELECT name, sum(pay) OVER (ORDER BY name ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) - pay FROM s ORDER BY name");
    p.same("SELECT name, lag(name, 0) OVER (ORDER BY name), lead(name, -1) OVER (ORDER BY name) FROM s ORDER BY name");
    p.same("SELECT name, CASE WHEN row_number() OVER (ORDER BY name) % 2 = 0 THEN 'even' ELSE 'odd' END FROM s ORDER BY name");
    p.same("SELECT name, coalesce(lag(pay) OVER (ORDER BY name), 0) + 1 FROM s ORDER BY name");
    p.same("SELECT (SELECT max(r) FROM (SELECT row_number() OVER () AS r FROM s AS i WHERE i.dept = o.dept)) FROM s AS o ORDER BY id");
    p.same("SELECT name, avg(born) OVER (ORDER BY born RANGE BETWEEN UNBOUNDED PRECEDING AND 1 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, first_value(pay) OVER (ORDER BY pay NULLS LAST RANGE BETWEEN 2 PRECEDING AND 2 FOLLOWING) FROM s ORDER BY name");
    p.same("SELECT name, json_group_array(name) OVER (PARTITION BY dept ORDER BY name) FROM s ORDER BY name");
    p.finish();
}
