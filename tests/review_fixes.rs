//! What the review of 2026-11-30 (Fable 5.2, Gemini's second speed round) found, each statement
//! run alone on SQLite and phai-sql so the kept plans and fast paths are the ones taken.

mod common;
use common::Pair;

fn each(p: &Pair, stmts: &[&str]) {
    for s in stmts {
        p.run(s);
    }
}

/// A kept INSERT plan remembers the table's last rowid (AppendHint). Inside one transaction other
/// statements change the last leaf in place, which must not leave that memory stale: the next
/// rowid is max(rowid) + 1, and the rows stay in order.
#[test]
fn next_rowid_after_other_changes_in_one_transaction() {
    let i = "INSERT INTO t(a) VALUES(0)";
    let cases: Vec<Vec<&str>> = vec![
        vec![i, i, "INSERT INTO t(rowid, a) VALUES(100, 0)", i, i],
        vec![i, i, "INSERT INTO t(a) VALUES(1), (2)", i, i],
        vec![i, i, "INSERT INTO t(a) SELECT a FROM t", i, i],
        vec!["SAVEPOINT s", i, i, "ROLLBACK TO s", i, "RELEASE s", "INSERT INTO t(rowid, a) VALUES(9, 9)", i],
        vec![i, i, i, "DELETE FROM t WHERE rowid = 3", i],
        vec![i, i, i, "DELETE FROM t WHERE a = 0", i],
    ];
    for (k, case) in cases.iter().enumerate() {
        let p = Pair::new(&format!("rf-rowid-{k}"));
        p.run("CREATE TABLE t(a)");
        p.run("BEGIN");
        each(&p, case);
        p.run("COMMIT");
        p.same("SELECT rowid, a FROM t ORDER BY rowid");
        p.finish();
    }
    // The same with an INTEGER PRIMARY KEY.
    let p = Pair::new("rf-rowid-ipk");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, a)");
    p.run("BEGIN");
    each(&p, &["INSERT INTO t(a) VALUES(0)", "INSERT INTO t(a) VALUES(0)", "INSERT INTO t(id, a) VALUES(77, 0)", "INSERT INTO t(a) VALUES(0)"]);
    p.run("COMMIT");
    p.same("SELECT id, a FROM t ORDER BY id");
    p.finish();
}

/// One-pass DELETE on a table with an index over the INTEGER PRIMARY KEY column itself, the WHERE
/// reading only the rowid (or nothing): every index entry of a deleted row must go.
#[test]
fn delete_with_an_index_on_the_integer_primary_key() {
    for (k, w) in ["id = 2", "id % 2 = 0", "1", "rowid % 3 <> 0", "id > 5 AND id < 1990"].iter().enumerate() {
        let p = Pair::new(&format!("rf-del-ipk-{k}"));
        p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, a)");
        p.run("CREATE INDEX i ON t(id)");
        p.run("CREATE INDEX j ON t(a, id)");
        p.run("INSERT INTO t WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 2000) SELECT x, x * 7 % 13 FROM n");
        p.run(&format!("DELETE FROM t WHERE {w}"));
        p.same("SELECT count(*) FROM t");
        p.same("SELECT count(*) FROM t INDEXED BY i WHERE id > 0");
        p.same("PRAGMA integrity_check");
        p.finish();
    }
}

/// GROUP BY: the key column shows the first row of its group, as SQLite does (1 and 1.0 are one
/// group).
#[test]
fn group_key_from_the_first_row() {
    let p = Pair::new("rf-group-first");
    p.run("CREATE TABLE t(a, b)");
    p.run("INSERT INTO t VALUES (1, 'x'), (1.0, 'y'), ('1', 'z'), (2.0, 'p'), (2, 'q'), ('A', 1), ('a', 2)");
    p.same("SELECT a, typeof(a), count(*) FROM t GROUP BY a ORDER BY 3, 2");
    p.same("SELECT a, typeof(a), count(*) FROM t GROUP BY a COLLATE NOCASE ORDER BY 3, 2");
    p.same("SELECT a + 0, typeof(a + 0) FROM t GROUP BY a + 0 ORDER BY 1");
    p.finish();
}

/// Smaller differences found on the way.
#[test]
fn small_differences() {
    let p = Pair::new("rf-small");
    p.same("SELECT sum('x'), typeof(sum('x')), sum(x'00'), total('x'), avg('x')");
    p.same("SELECT substr('hello', -9223372036854775808), substr('hello', -9223372036854775807)");
    p.same("SELECT 'ab' || char(0) || 'cd' LIKE 'ab', 'ab' || char(0) || 'cd' LIKE 'ab%'");
    p.run("CREATE TABLE t(a)");
    p.run("INSERT INTO t(_rowid_, oid) VALUES (20, 21)");
    p.run("INSERT INTO t(oid, rowid, a) VALUES (30, 31, 1)");
    p.same("SELECT rowid, a FROM t ORDER BY rowid");
    p.finish();
}

/// substr() has three ways in (func::substr, call_ref on borrowed text, the flat VM's Substr):
/// every one on a grid of starts and lengths, i64's ends too, text (ASCII and Thai) and blobs.
#[test]
fn substr_on_every_path() {
    let p = Pair::new("rf-substr");
    let starts = ["-9223372036854775808", "-9223372036854775807", "-9", "-5", "-4", "-1", "0", "1", "2", "5", "6", "9223372036854775807"];
    let lens = ["-9223372036854775808", "-9223372036854775807", "-7", "-3", "-1", "0", "1", "3", "7", "9223372036854775807"];
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, x, y)");
    p.run("INSERT INTO t(x) VALUES ('hello'), ('สวัสดีครับ'), (x'0102030405'), ('')");
    for s in starts {
        p.same(&format!("SELECT substr('hello', {s}), substr('สวัสดี', {s}), substr(x'0102030405', {s})"));
        p.same(&format!("SELECT id, substr(x, {s}) FROM t ORDER BY id"));
        p.run(&format!("UPDATE t SET y = substr(x, {s})"));
        p.same("SELECT id, y, typeof(y) FROM t ORDER BY id");
        for l in lens {
            p.same(&format!("SELECT substr('hello', {s}, {l}), substr('สวัสดี', {s}, {l}), substr(x'0102030405', {s}, {l})"));
            p.same(&format!("SELECT id, substr(x, {s}, {l}) FROM t ORDER BY id"));
            p.run(&format!("UPDATE t SET y = substr(x, {s}, {l})"));
            p.same("SELECT id, y, typeof(y) FROM t ORDER BY id");
        }
    }
    p.finish();
}
