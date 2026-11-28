//! Seeds for the `sidecar` and `mysql` fuzz targets (fuzz/corpus is ignored by git, so this
//! makes them again): real hot journals and -wal files, MySQL statements, and prepared
//! statement parameters. `cargo run --release --example fuzz_seeds`
//!
//! The sidecar seeds are made against files like the target's own bases, so their page numbers
//! and sizes fit.

use phai_sql::Database;
use std::path::{Path, PathBuf};

fn side(p: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}{ext}", p.display()))
}

fn fill(db: &Database) {
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
    db.execute("INSERT INTO t(k, v) SELECT 'k' || value, zeroblob(value * 7) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 300) SELECT value FROM s)", &[]).unwrap();
}

fn main() {
    let out = Path::new("fuzz/corpus");
    let dir = std::env::temp_dir().join("phai-fuzz-seeds");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(out.join("sidecar")).unwrap();
    std::fs::create_dir_all(out.join("mysql")).unwrap();
    let txn = "BEGIN; UPDATE t SET k = k || 'x' WHERE id % 3 = 0; DELETE FROM t WHERE id % 7 = 0; INSERT INTO t(k, v) VALUES ('n', randomblob(9000)); COMMIT;";
    let mut n = 0;
    // Hot journals: the commit cut at different writes leaves the journal as it was then.
    for cut in [1u64, 2, 3, 5, 8] {
        let p = dir.join(format!("r{cut}.db"));
        let db = Database::create(&p).unwrap();
        fill(&db);
        phai_sql::testing::crash_after(Some(cut));
        let _ = db.execute(txn, &[]);
        phai_sql::testing::crash_after(None);
        drop(db);
        if let Ok(j) = std::fs::read(side(&p, "-journal")) {
            let mut seed = vec![0u8];
            seed.extend(j);
            std::fs::write(out.join("sidecar").join(format!("journal-{cut}")), seed).unwrap();
            n += 1;
        }
    }
    // -wal files with committed frames (and one cut in the middle of its frames).
    for (k, cut) in [None, Some(3u64)].into_iter().enumerate() {
        let p = dir.join(format!("w{k}.db"));
        let db = Database::create(&p).unwrap();
        db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        fill(&db);
        drop(db);
        let db = Database::open_writable(&p).unwrap();
        db.set_wal_autocheckpoint(0);
        phai_sql::testing::crash_after(cut);
        let _ = db.execute(txn, &[]);
        let _ = db.execute("INSERT INTO t(k) VALUES ('after')", &[]);
        phai_sql::testing::crash_after(None);
        if let Ok(w) = std::fs::read(side(&p, "-wal")) {
            let mut seed = vec![1u8];
            seed.extend(w);
            std::fs::write(out.join("sidecar").join(format!("wal-{k}")), seed).unwrap();
            n += 1;
        }
        drop(db);
    }
    // MySQL statements, as clients and mysqldump write them.
    let sql = [
        "CREATE TABLE `items` (`id` int(11) unsigned NOT NULL AUTO_INCREMENT, `name` varchar(50) NOT NULL DEFAULT '' COMMENT 'x', `kind` enum('a','b') DEFAULT 'a', `at` datetime DEFAULT CURRENT_TIMESTAMP, PRIMARY KEY (`id`), KEY `n` (`name`(10)), UNIQUE KEY `u` (`kind`,`name`)) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
        "/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */; /*!50503 SET NAMES utf8mb4 */; LOCK TABLES `items` WRITE; INSERT INTO `items` VALUES (1,'it\\'s',\"q\\\"\",'2024-01-01 00:00:00'); UNLOCK TABLES;",
        "INSERT INTO t(a, b) VALUES (1, 2) ON DUPLICATE KEY UPDATE b = VALUES(b) + 1, a = CONCAT(a, 'x', LENGTH(b))",
        "SELECT GROUP_CONCAT(DISTINCT name ORDER BY name SEPARATOR '; '), LOCATE('a', name), NOW(), 7 / 2 FROM t WHERE x = ? # c\n -- d\n",
        "CREATE TRIGGER tr AFTER INSERT ON t FOR EACH ROW BEGIN UPDATE u SET n = n + 1; END; SELECT 1",
    ];
    for (k, s) in sql.iter().enumerate() {
        let mut seed = vec![0u8];
        seed.extend_from_slice(s.as_bytes());
        std::fs::write(out.join("mysql").join(format!("sql-{k}")), seed).unwrap();
    }
    // Parameters: (type, flag) then the value, for each type a client sends.
    let mut p = vec![1u8];
    p.extend([8, 0]);
    p.extend(42i64.to_le_bytes());
    p.extend([5, 0]);
    p.extend(1.5f64.to_le_bytes());
    p.extend([253, 0, 3, b'a', b'b', b'c']);
    p.extend([12, 0, 7, 0xe8, 0x07, 2, 29, 23, 59, 59]);
    p.extend([11, 0, 8, 0, 1, 0, 0, 0, 2, 3, 4]);
    p.extend([1, 0x80, 255]);
    std::fs::write(out.join("mysql").join("params"), p).unwrap();
    println!("{n} sidecar seeds, {} mysql seeds", sql.len() + 1);
}
