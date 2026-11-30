//! Review step 4c (Fable, 2026-11-30: the query engine), its window-function items: each
//! difference it confirmed against SQLite 3.54.1, here so it stays fixed.

mod common;
use common::Pair;

const S1: &str = "CREATE TABLE t1(a INTEGER PRIMARY KEY, b, c TEXT, d REAL);
INSERT INTO t1 VALUES (1,1,'1',1.0),(2,NULL,'b',2.5),(3,'3','B',NULL),(4,2,NULL,2),(5,'x','x',-1),(6,2.0,'2',2.0),(7,NULL,NULL,NULL);
CREATE TABLE t2(x INT, y TEXT COLLATE NOCASE, z);
INSERT INTO t2 VALUES (1,'B',x'31'),(2,'b','2'),(NULL,'X',NULL),(2,NULL,2.0),(3,'c','3'),(1,'1',1);";

fn pair(name: &str) -> Pair {
    let p = Pair::new(name);
    p.run(S1);
    p
}

/// PARTITION BY and ORDER BY compare by the expression's collation (an explicit COLLATE).
#[test]
fn explicit_collation() {
    let p = pair("r4c-coll");
    for q in [
        "SELECT a, count(*) OVER (PARTITION BY c COLLATE NOCASE) FROM t1 ORDER BY a",
        "SELECT a, rank() OVER (ORDER BY c COLLATE NOCASE), dense_rank() OVER (ORDER BY c COLLATE NOCASE DESC) FROM t1 ORDER BY a",
        "SELECT a, count(*) OVER (ORDER BY c COLLATE NOCASE RANGE CURRENT ROW) FROM t1 ORDER BY a",
        "SELECT a, max(c COLLATE NOCASE) OVER (), min(c COLLATE NOCASE) OVER (ORDER BY a) FROM t1 ORDER BY a",
        "SELECT a, max(c COLLATE NOCASE) OVER (ORDER BY a ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING) FROM t1 ORDER BY a",
        "SELECT a, count(*) OVER (ORDER BY c COLLATE NOCASE RANGE BETWEEN 1 PRECEDING AND 1 FOLLOWING) FROM t1 ORDER BY a",
    ] {
        p.same(q);
    }
    p.finish();
}

/// A column's declared collation: needs the compiler (exec.rs) to hand the stage's collations
/// to window.rs, which it doesn't yet.
#[test]
#[ignore = "needs exec.rs to pass the window stage's column collations"]
fn column_collation() {
    let p = pair("r4c-colcoll");
    p.same("SELECT x, count(*) OVER (PARTITION BY y), rank() OVER (ORDER BY y) FROM t2 ORDER BY rowid");
    p.same("SELECT x, max(y) OVER (), min(y) OVER (ORDER BY x ROWS 1 PRECEDING) FROM t2 ORDER BY rowid");
    p.finish();
}

/// RANGE frames with offsets, as SQLite's cursors move: an empty frame after UNBOUNDED
/// PRECEDING, NULL and text rows beyond the numbers, NULLS FIRST / LAST either way.
#[test]
fn range_frames() {
    let p = pair("r4c-range");
    p.same("SELECT a, sum(a) OVER (ORDER BY d DESC RANGE BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) FROM t1 ORDER BY a");
    p.same("SELECT a, sum(a) OVER (ORDER BY d NULLS LAST RANGE BETWEEN 1 FOLLOWING AND UNBOUNDED FOLLOWING) FROM t1 ORDER BY a");
    p.run("CREATE TABLE r(a INTEGER PRIMARY KEY, k);
        INSERT INTO r(k) VALUES (1),(NULL),('3'),(2),('x'),(2.0),(NULL),(x'41'),(-1.5),(9223372036854775807),('a'),(4),(2.5),(-9223372036854775808),(x'00'),(1)");
    let frames = [
        "RANGE BETWEEN 1 PRECEDING AND 1 FOLLOWING",
        "RANGE BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING",
        "RANGE BETWEEN 1 FOLLOWING AND UNBOUNDED FOLLOWING",
        "RANGE BETWEEN 2 PRECEDING AND 1 PRECEDING",
        "RANGE BETWEEN 1 FOLLOWING AND 2 FOLLOWING",
        "RANGE BETWEEN CURRENT ROW AND 1 FOLLOWING",
        "RANGE BETWEEN 1 PRECEDING AND CURRENT ROW",
        "RANGE BETWEEN 0.5 PRECEDING AND 0.5 FOLLOWING",
        "RANGE BETWEEN 1 PRECEDING AND UNBOUNDED FOLLOWING",
        "RANGE BETWEEN UNBOUNDED PRECEDING AND 2 FOLLOWING",
        "RANGE 0 PRECEDING",
        "RANGE BETWEEN 1 PRECEDING AND 1 FOLLOWING EXCLUDE CURRENT ROW",
    ];
    for dir in ["", " DESC", " NULLS LAST", " DESC NULLS FIRST"] {
        for f in frames {
            for part in ["", "PARTITION BY a % 3 "] {
                p.same(&format!("SELECT a, sum(a) OVER w, count(*) OVER w, min(a) OVER w FROM r WINDOW w AS ({part}ORDER BY k{dir} {f}) ORDER BY a"));
            }
        }
    }
    p.finish();
}

/// Frame offsets as SQLite checks them: an integer for ROWS and GROUPS (text that is one too),
/// a number for RANGE, the ending offset's own message.
#[test]
fn frame_offsets() {
    let p = pair("r4c-offsets");
    for q in [
        "SELECT a, sum(a) OVER (ORDER BY a ROWS 1.5 PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS BETWEEN 1 PRECEDING AND 1.5 FOLLOWING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a GROUPS 1.5 PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS NULL PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS BETWEEN CURRENT ROW AND NULL FOLLOWING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS 'x' PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS -1 PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS '-1' PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a RANGE 'x' PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a RANGE NULL PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a RANGE BETWEEN 1 PRECEDING AND -1 FOLLOWING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a RANGE BETWEEN 1 PRECEDING AND x'01' FOLLOWING) FROM t1",
    ] {
        p.run(q);
    }
    for q in [
        "SELECT a, sum(a) OVER (ORDER BY a ROWS '1' PRECEDING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS BETWEEN 1.0 PRECEDING AND '2.0' FOLLOWING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a GROUPS BETWEEN ' 1 ' PRECEDING AND 1 FOLLOWING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a RANGE BETWEEN '1' PRECEDING AND '1.5' FOLLOWING) FROM t1",
        "SELECT a, sum(a) OVER (ORDER BY a ROWS BETWEEN 9223372036854775807 PRECEDING AND 9223372036854775807 FOLLOWING) FROM t1",
    ] {
        p.same(q);
    }
    p.finish();
}

/// ntile, lag, lead and nth_value take their numbers as SQLite does.
#[test]
fn function_arguments() {
    let p = pair("r4c-args");
    for q in [
        "SELECT a, ntile('2') OVER (ORDER BY a), ntile(2.5) OVER (ORDER BY a), ntile('3x') OVER (ORDER BY a) FROM t1",
        "SELECT a, ntile(8 - a) OVER (ORDER BY a), ntile(a) OVER (ORDER BY a DESC) FROM t1 ORDER BY a",
        "SELECT a, lag(a, '1') OVER (ORDER BY a), lag(a, NULL) OVER (ORDER BY a), lag(a, NULL, 9) OVER (ORDER BY a) FROM t1",
        "SELECT a, lead(a, 1.5) OVER (ORDER BY a), lead(a, 2.0) OVER (ORDER BY a), lead(a, 'x') OVER (ORDER BY a), lead(a, '2.0', 0) OVER (ORDER BY a) FROM t1",
        "SELECT a, lag(a, -1) OVER (ORDER BY a), lead(a, -2, 'd') OVER (ORDER BY a), lag(a, x'32') OVER (ORDER BY a) FROM t1",
        "SELECT a, lag(a, 9223372036854775807) OVER (ORDER BY a), lead(a, 9223372036854775807) OVER (ORDER BY a), lag(a, -9223372036854775808) OVER (ORDER BY a) FROM t1",
        "SELECT a, lag(a, b) OVER (ORDER BY a), lead(a, d) OVER (ORDER BY a) FROM t1",
        "SELECT a, nth_value(a, '2') OVER (ORDER BY a), nth_value(a, 2.0) OVER (ORDER BY a), nth_value(a, ' 3 ') OVER (ORDER BY a) FROM t1",
    ] {
        p.same(q);
    }
    for q in [
        "SELECT ntile(0) OVER (ORDER BY a) FROM t1",
        "SELECT ntile(NULL) OVER (ORDER BY a) FROM t1",
        "SELECT ntile('x') OVER (ORDER BY a) FROM t1",
        "SELECT ntile(0.5) OVER (ORDER BY a) FROM t1",
        "SELECT nth_value(a, 2.5) OVER (ORDER BY a) FROM t1",
        "SELECT nth_value(a, '2.5') OVER (ORDER BY a) FROM t1",
        "SELECT nth_value(a, NULL) OVER (ORDER BY a) FROM t1",
        "SELECT nth_value(a, 0) OVER (ORDER BY a) FROM t1",
    ] {
        p.run(q);
    }
    p.finish();
}

/// min() and max() over a frame that doesn't start at UNBOUNDED PRECEDING: SQLite keeps the
/// frame in an index and takes its last entry, so of equal values the latest row's; a running
/// frame or one with EXCLUDE steps the aggregate, which keeps the first.
#[test]
fn min_max_of_equals() {
    let p = pair("r4c-minmax");
    p.run("CREATE TABLE m(a INTEGER PRIMARY KEY, b); INSERT INTO m(b) VALUES (2), (2.0), (1), (1.0), (2), (1.0), (1)");
    for q in [
        "SELECT a, min(b) OVER (ORDER BY a ROWS BETWEEN 2 PRECEDING AND CURRENT ROW) FROM t1",
        "SELECT a, min(b) OVER w, max(b) OVER w FROM m WINDOW w AS (ORDER BY a ROWS BETWEEN 2 PRECEDING AND 1 FOLLOWING) ORDER BY a",
        "SELECT a, min(b) OVER w, max(b) OVER w FROM m WINDOW w AS (ORDER BY a ROWS BETWEEN 1 FOLLOWING AND 3 FOLLOWING) ORDER BY a",
        "SELECT a, min(b) OVER w, max(b) OVER w FROM m WINDOW w AS (ORDER BY a ROWS BETWEEN UNBOUNDED PRECEDING AND 1 FOLLOWING) ORDER BY a",
        "SELECT a, min(b) OVER w, max(b) OVER w FROM m WINDOW w AS (ORDER BY a ROWS BETWEEN 2 PRECEDING AND 2 FOLLOWING EXCLUDE CURRENT ROW) ORDER BY a",
        "SELECT a, min(b) OVER w, max(b) OVER w FROM m WINDOW w AS (ORDER BY b RANGE BETWEEN 0 PRECEDING AND 0 FOLLOWING) ORDER BY a",
        "SELECT a, min(b) FILTER (WHERE a <> 3) OVER w, max(b) FILTER (WHERE a > 1) OVER w FROM m WINDOW w AS (ORDER BY a ROWS 3 PRECEDING) ORDER BY a",
    ] {
        p.same(q);
    }
    p.finish();
}

/// A window name defined twice: SQLite takes the later definition.
#[test]
fn window_defined_twice() {
    let p = pair("r4c-twice");
    p.same("SELECT a, sum(a) OVER w FROM t1 WINDOW w AS (ORDER BY a), w AS (ORDER BY a DESC) ORDER BY a");
    p.same("SELECT a, sum(a) OVER (w ROWS 1 PRECEDING) FROM t1 WINDOW w AS (ORDER BY a), w AS (ORDER BY a DESC) ORDER BY a");
    p.finish();
}
