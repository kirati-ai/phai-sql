//! The plan the engine chose for a SELECT (`Database::query_plan`): how it reads each table and
//! what it sorts, in the words SQLite's EXPLAIN QUERY PLAN uses for the same thing. The
//! statement EXPLAIN QUERY PLAN itself stays unsupported (its rows are numbered by SQLite's
//! bytecode).

use phai_sql::{Database, PlanStep, Role};

fn db() -> (std::path::PathBuf, Database) {
    let p = std::env::temp_dir().join(format!("phai-plan-{}-{}.db", std::process::id(), std::thread::current().name().unwrap_or("t").replace("::", "-")));
    let _ = std::fs::remove_file(&p);
    let db = Database::create(&p).unwrap();
    for s in [
        "CREATE TABLE t (id INTEGER PRIMARY KEY, a INTEGER, b TEXT, c TEXT)",
        "CREATE INDEX ta ON t (a)",
        "CREATE INDEX tb ON t (b, c)",
        "CREATE TABLE u (id INTEGER PRIMARY KEY, t_id INTEGER, n TEXT)",
        "CREATE INDEX ut ON u (t_id)",
    ] {
        db.execute(s, &[]).unwrap();
    }
    (p, db)
}

fn plan(db: &Database, sql: &str) -> Vec<String> {
    db.query_plan(sql).unwrap().into_iter().map(|PlanStep { depth, detail }| format!("{}{detail}", "  ".repeat(depth))).collect()
}

#[test]
fn how_each_table_is_read() {
    let (p, db) = db();
    assert_eq!(plan(&db, "SELECT * FROM t"), ["SCAN t"]);
    assert_eq!(plan(&db, "SELECT * FROM t WHERE id = 5"), ["SEARCH t USING INTEGER PRIMARY KEY (rowid=?)"]);
    assert_eq!(plan(&db, "SELECT * FROM t WHERE id > 5 AND id < 9"), ["SEARCH t USING INTEGER PRIMARY KEY (rowid>? AND rowid<?)"]);
    assert_eq!(plan(&db, "SELECT * FROM t WHERE a = 1"), ["SEARCH t USING INDEX ta (a=?)"]);
    // Every column read is in the index: the table is not visited.
    assert_eq!(plan(&db, "SELECT b, c FROM t WHERE b = 'x'"), ["SEARCH t USING COVERING INDEX tb (b=?)"]);
    assert_eq!(plan(&db, "SELECT * FROM t WHERE b = 'x' AND c > 'm'"), ["SEARCH t USING INDEX tb (b=? AND c>?)"]);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn joins_sorts_and_compounds() {
    let (p, db) = db();
    assert_eq!(plan(&db, "SELECT t.b, u.n FROM t JOIN u ON u.t_id = t.id"), ["SCAN t", "SEARCH u USING INDEX ut (t_id=?)"]);
    assert_eq!(plan(&db, "SELECT t.b, u.n FROM t LEFT JOIN u ON u.t_id = t.id"), ["SCAN t", "SEARCH u USING INDEX ut (t_id=?) LEFT-JOIN"]);
    assert_eq!(plan(&db, "SELECT * FROM t ORDER BY c"), ["SCAN t", "USE TEMP B-TREE FOR ORDER BY"]);
    // SQLite reads the narrower covering index whole (its plan, checked).
    assert_eq!(plan(&db, "SELECT c, count(*) FROM t GROUP BY c"), ["SCAN t USING COVERING INDEX tb", "USE TEMP B-TREE FOR GROUP BY"]);
    assert_eq!(plan(&db, "SELECT DISTINCT c FROM t"), ["SCAN t USING COVERING INDEX tb", "USE TEMP B-TREE FOR DISTINCT"]);
    assert_eq!(plan(&db, "SELECT a FROM t UNION SELECT t_id FROM u"), ["COMPOUND QUERY", "  LEFT-MOST SUBQUERY", "    SCAN t USING COVERING INDEX ta", "  UNION USING TEMP B-TREE", "    SCAN u USING COVERING INDEX ut"]);
    assert_eq!(plan(&db, "SELECT * FROM (SELECT a FROM t WHERE a = 2)"), ["SCAN (subquery)", "  SEARCH t USING COVERING INDEX ta (a=?)"], "only a is read: the index covers it");
    assert_eq!(plan(&db, "VALUES (1), (2)"), ["SCAN 2 CONSTANT ROWS"]);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn only_a_select_has_a_plan_here() {
    let (p, db) = db();
    let e = db.query_plan("DELETE FROM t WHERE a = 1").unwrap_err().to_string();
    assert!(e.contains("not supported yet") && e.contains("SELECT only"), "{e}");
    // The statement SQLite has is refused, not answered differently.
    assert!(db.query("EXPLAIN QUERY PLAN SELECT * FROM t", &[]).is_err());
    assert!(db.query_plan("SELECT * FROM nowhere").is_err());
    let _ = std::fs::remove_file(&p);
}

#[test]
fn a_restricted_connection_plans_only_what_it_may_run() {
    let (p, db) = db();
    db.execute("CREATE TABLE _phai_columns(\"table\" TEXT, \"column\" TEXT, label TEXT, mask TEXT); INSERT INTO _phai_columns VALUES ('t', 'c', 'secret', NULL)", &[]).unwrap();
    db.set_role(Role::Ai);
    // A function on a secret column is refused to run: its plan is refused the same way.
    let run = db.query("SELECT hex(c) FROM t", &[]).unwrap_err().to_string();
    assert_eq!(db.query_plan("SELECT hex(c) FROM t").unwrap_err().to_string(), run);
    assert_eq!(plan(&db, "SELECT a FROM t WHERE a = 1"), ["SEARCH t USING COVERING INDEX ta (a=?)"]);
    db.set_role(Role::Owner);
    assert!(db.query_plan("SELECT hex(c) FROM t").is_ok());
    let _ = std::fs::remove_file(&p);
}
