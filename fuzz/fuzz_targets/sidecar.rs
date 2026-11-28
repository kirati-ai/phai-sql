//! A hot journal (byte 0 even) or a -wal (odd) of any bytes beside a good database file. Opening
//! it plays the journal back or reads the WAL; then integrity_check, every row, and a write. Any
//! of them may fail, none may panic or hang.
#![no_main]

use libfuzzer_sys::fuzz_target;
use phai_sql::Database;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The two good files the bytes go beside: one in rollback mode, one in WAL mode.
fn bases() -> &'static (Vec<u8>, Vec<u8>) {
    static B: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    B.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("phai-fuzz-base-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, wal: bool| {
            let p = dir.join(name);
            let db = Database::create(&p).unwrap();
            if wal {
                db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
            }
            db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
            db.execute("INSERT INTO t(k, v) SELECT 'k' || value, zeroblob(value * 7) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 300) SELECT value FROM s)", &[]).unwrap();
            drop(db);
            std::fs::read(&p).unwrap()
        };
        (make("r.db", false), make("w.db", true))
    })
}

fn side(p: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}{ext}", p.display()))
}

fuzz_target!(|data: &[u8]| {
    let Some((&which, rest)) = data.split_first() else { return };
    let (rollback, wal) = bases();
    let dir = std::env::temp_dir().join(format!("phai-fuzz-side-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join("x.db");
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(side(&p, ext));
    }
    if which & 1 == 0 {
        std::fs::write(&p, rollback).unwrap();
        std::fs::write(side(&p, "-journal"), rest).unwrap();
    } else {
        std::fs::write(&p, wal).unwrap();
        std::fs::write(side(&p, "-wal"), rest).unwrap();
    }
    let Ok(db) = Database::open_writable(&p) else { return };
    let _ = db.query("PRAGMA integrity_check", &[]);
    let _ = db.query("SELECT count(*), sum(length(v)) FROM t WHERE k > ''", &[]);
    if let Ok(rows) = db.rows("t") {
        for r in rows.take(400) {
            let _ = r;
        }
    }
    let _ = db.execute("INSERT INTO t(k, v) VALUES ('new', randomblob(5000))", &[]);
    let _ = db.execute("DELETE FROM t WHERE id % 5 = 0", &[]);
});
