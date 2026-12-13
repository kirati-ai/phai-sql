//! A DEFAULT the engine works out with a query of its own (CURRENT_TIMESTAMP, an expression in
//! brackets) inside an INSERT: that query's end must not let go of the write the INSERT holds.
//! In WAL mode it once ended the WAL write before the first row was written (a debug build
//! panicked at wal.rs `self.writing`, a release build wrote without the -shm's WRITE lock); in
//! the rollback journal modes it lowered RESERVED to SHARED. Found by phai-phs's converted Phai
//! ERP, whose tables all have `created_at ... DEFAULT CURRENT_TIMESTAMP`.

mod common;
use common::temp;
use phai_sql::{Database, Value};

fn count(db: &Database, sql: &str) -> i64 {
    match db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Integer(n) => n,
        ref v => panic!("{v:?}"),
    }
}

#[test]
fn inserts_with_a_worked_out_default_in_every_journal_mode() {
    for mode in ["wal", "delete", "truncate", "persist", "memory"] {
        let p = temp(&format!("nested-default-{mode}.db"));
        let db = Database::create(&p).unwrap();
        db.execute(&format!("PRAGMA journal_mode = {mode}"), &[]).unwrap();
        db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, a TEXT, b TEXT DEFAULT CURRENT_TIMESTAMP, c INTEGER DEFAULT (1 + 2))", &[]).unwrap();
        db.execute("INSERT INTO t (a) VALUES ('x')", &[]).unwrap();
        db.execute("INSERT INTO t (a) VALUES ('y'), ('z')", &[]).unwrap();
        for i in 0..20 {
            db.execute("INSERT INTO t (a) VALUES (?)", &[Value::Text(format!("r{i}"))]).unwrap();
        }
        // Inside BEGIN ... COMMIT too, and a rollback takes them back.
        db.execute("BEGIN", &[]).unwrap();
        db.execute("INSERT INTO t (a) VALUES ('in')", &[]).unwrap();
        db.execute("COMMIT", &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        db.execute("INSERT INTO t (a) VALUES ('gone')", &[]).unwrap();
        db.execute("ROLLBACK", &[]).unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM t"), 24, "{mode}");
        assert_eq!(count(&db, "SELECT count(*) FROM t WHERE b IS NULL OR length(b) <> 19 OR c <> 3"), 0, "{mode}");
        assert_eq!(db.query("PRAGMA integrity_check", &[]).unwrap().rows[0][0], Value::Text("ok".into()), "{mode}");
        drop(db);
        // What was written is there for the next connection.
        let again = Database::open(&p).unwrap();
        assert_eq!(count(&again, "SELECT count(*) FROM t"), 24, "{mode}");
    }
}

/// While one connection's INSERT works out its default, it still holds the write: another
/// connection that tries to write meanwhile is told the file is busy, and nothing is lost.
#[test]
fn the_write_is_held_while_the_default_is_worked_out() {
    for mode in ["wal", "delete"] {
        let p = temp(&format!("nested-default-held-{mode}.db"));
        let db = Database::create(&p).unwrap();
        db.execute(&format!("PRAGMA journal_mode = {mode}"), &[]).unwrap();
        db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, b TEXT DEFAULT CURRENT_TIMESTAMP)", &[]).unwrap();
        let other = Database::open_writable(&p).unwrap();
        other.execute("PRAGMA busy_timeout = 0", &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        db.execute("INSERT INTO t DEFAULT VALUES", &[]).unwrap();
        assert!(other.execute("INSERT INTO t DEFAULT VALUES", &[]).is_err(), "{mode}: the other connection wrote inside our transaction");
        db.execute("COMMIT", &[]).unwrap();
        other.execute("INSERT INTO t DEFAULT VALUES", &[]).unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM t"), 2, "{mode}");
    }
}
