//! Row values (sqlite.org/rowvalue.html), against SQLite: comparisons with their NULLs, IN,
//! row subqueries, and UPDATE ... SET (a, b) = ....

mod common;
use common::Pair;

#[test]
fn comparing_rows() {
    let p = Pair::new("rowvalue");
    let vals = ["1", "2", "NULL"];
    // Every comparison of two 2-part rows built from 1, 2 and NULL, as SQLite answers it.
    let mut terms = Vec::new();
    for a in vals {
        for b in vals {
            for c in vals {
                for d in vals {
                    for op in ["=", "<>", "<", "<=", ">", ">=", "IS", "IS NOT"] {
                        terms.push(format!("({a}, {b}) {op} ({c}, {d})"));
                    }
                }
            }
        }
    }
    for chunk in terms.chunks(40) {
        p.same(&format!("SELECT {}", chunk.join(", ")));
    }
    p.same("SELECT (1, 2, 3) < (1, 2, 4), (1, 2, 3) = (1, 2, 3), (1, NULL, 3) < (1, 2, 4), (1, 2, 3) >= (1, 3, 0)");
    p.finish();
}

#[test]
fn rows_in_queries() {
    let p = Pair::new("rowvalue-q");
    p.run("CREATE TABLE t(a INT, b INT, c TEXT)");
    p.run("CREATE INDEX t_ab ON t(a, b)");
    p.run("INSERT INTO t VALUES (1, 1, 'x'), (1, 2, 'y'), (2, 1, 'z'), (2, 2, 'w'), (3, NULL, 'v')");
    p.same("SELECT c FROM t WHERE (a, b) = (1, 2)");
    p.same("SELECT c FROM t WHERE (a, b) > (1, 1) ORDER BY a, b");
    p.same("SELECT c FROM t WHERE (a, b) IN ((1, 1), (2, 2), (3, NULL)) ORDER BY c");
    p.same("SELECT c FROM t WHERE (a, b) NOT IN ((1, 1), (2, 2)) ORDER BY c");
    p.same("SELECT c FROM t WHERE (a, b) IN (SELECT b, a FROM t WHERE c > 'w') ORDER BY c");
    p.same("SELECT c FROM t WHERE (a, b) NOT IN (SELECT b, a FROM t WHERE c IN ('y', 'z')) ORDER BY c");
    p.same("SELECT c FROM t WHERE (a, b) = (SELECT max(a), min(b) FROM t)");
    p.same("SELECT c FROM t WHERE (b, a) < (SELECT 2, 2) ORDER BY c");
    // UPDATE ... SET (a, b) = ...
    p.run("UPDATE t SET (a, b) = (b, a) WHERE c IN ('y', 'z')");
    p.run("UPDATE t SET (b, c) = (SELECT 9, 'nine') WHERE a = 3");
    p.run("UPDATE t SET (a, b) = (1, 2, 3)");
    p.run("SELECT (1, 2) + 1");
    p.same("SELECT * FROM t ORDER BY rowid");
    p.finish();
}
