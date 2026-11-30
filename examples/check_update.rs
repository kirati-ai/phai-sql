//! What CHECK constraints cost an UPDATE of every row, on SQLite and on phai-sql: the table as
//! phai-sql-server makes it from MySQL's `INT` / `VARCHAR(40)` (its strict-mode CHECKs), and the
//! same table without them, each the best of 5. `check_update [rows, default 100000]`
use phai_sql::Database;
use rusqlite::Connection;
use std::time::Instant;

const WITH: &str = r#"CREATE TABLE t ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "name" varchar(40) NOT NULL CONSTRAINT "phai_len_name" CHECK (length("name") <= 40), "price" double NOT NULL, "qty" int NOT NULL CONSTRAINT "phai_int_qty" CHECK ("qty" IS NULL OR (typeof("qty") = 'integer' AND "qty" BETWEEN -2147483648 AND 2147483647)))"#;
const WITHOUT: &str = r#"CREATE TABLE t ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "name" varchar(40) NOT NULL, "price" double NOT NULL, "qty" int NOT NULL)"#;

fn main() {
    let rows: i64 = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(100_000);
    let fill = format!("INSERT INTO t(name, price, qty) WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < {rows}) SELECT 'n' || i, i / 10.0, i % 50 FROM c");
    println!("UPDATE of {rows} rows, ms       SQLite  phai-sql");
    for (label, schema) in [("with the server's CHECKs", WITH), ("without CHECKs", WITHOUT)] {
        for set in ["price = price * 1.1", "qty = qty + 1"] {
          let (mut bs, mut bp) = (f64::MAX, f64::MAX);
          for _ in 0..5 {
            let dir = std::env::temp_dir().join("phai-check-update");
            std::fs::create_dir_all(&dir).unwrap();
            let p1 = dir.join("sqlite.db");
            let p2 = dir.join("phai.db");
            let _ = std::fs::remove_file(&p1);
            let _ = std::fs::remove_file(&p2);
            let c = Connection::open(&p1).unwrap();
            c.execute_batch(&format!("{schema}; {fill};")).unwrap();
            let t = Instant::now();
            c.execute(&format!("UPDATE t SET {set}"), []).unwrap();
            let s = t.elapsed().as_secs_f64() * 1e3;
            drop(c);
            let db = Database::create(&p2).unwrap();
            db.execute(schema, &[]).unwrap();
            db.execute(&fill, &[]).unwrap();
            let t = Instant::now();
            db.execute(&format!("UPDATE t SET {set}"), &[]).unwrap();
            let p = t.elapsed().as_secs_f64() * 1e3;
            bs = bs.min(s);
            bp = bp.min(p);
          }
          println!("{label:26} {set:22} {bs:8.1} {bp:9.1}");
        }
    }
}
