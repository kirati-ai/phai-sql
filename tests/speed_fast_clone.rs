mod common;

use common::Pair;
use phai_sql::server::{set_password, Config, Server};
use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn fast_col_checks_and_record_encoding_match_sqlite() {
    let p = Pair::new("fast-clone-checks-and-record");
    p.run(
        "CREATE TABLE strict_items (
            id INTEGER PRIMARY KEY,
            code TEXT NOT NULL,
            body BLOB,
            age INT,
            delta INT,
            note TEXT DEFAULT 'ปกติ',
            CONSTRAINT phai_len_code CHECK (length(code) <= 5),
            CONSTRAINT phai_len_body CHECK (octet_length(body) <= 6),
            CONSTRAINT phai_rng_age CHECK (age IS NULL OR (typeof(age) = 'integer' AND age >= 0 AND age <= 255)),
            CONSTRAINT phai_rng_delta CHECK (delta IS NULL OR (typeof(delta) = 'integer' AND delta >= -128 AND delta <= 127))
        );
        CREATE UNIQUE INDEX u_code_age ON strict_items(code, age);
        CREATE INDEX idx_delta ON strict_items(delta);",
    );

    // Valid boundary cases: ASCII 5 chars, Thai 5 chars (15 UTF-8 bytes), NULLs, min/max integers, 6-byte blob.
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (1, 'abcde', X'010203040506', 0, -128)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (2, 'กขคงจ', X'', 255, 127)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (3, '', NULL, NULL, NULL)");

    // Exact SQLite errors on every FastColCheck failure branch.
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (10, 'abcdef', NULL, 1, 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (11, 'กขคงจฉ', NULL, 1, 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (12, 'ok', X'01020304050607', 1, 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (13, 'ok', NULL, -1, 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (14, 'ok', NULL, 256, 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (15, 'ok', NULL, 1, -129)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (16, 'ok', NULL, 1, 128)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (17, 'ok', NULL, 'ไม่ใช่ตัวเลข', 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (18, 'ok', NULL, 12.75, 0)");
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (19, NULL, NULL, 1, 0)");
    // Duplicate UNIQUE index key must fail identically and roll back cleanly.
    p.run("INSERT INTO strict_items(id, code, body, age, delta) VALUES (20, 'abcde', NULL, 0, 10)");

    // Multi-row statement where row 3 violates CHECK: rows 1 and 2 must roll back atomically.
    p.run(
        "INSERT INTO strict_items(id, code, body, age, delta) VALUES
            (30, 'หนึ่ง', X'01', 10, 1),
            (31, 'สอง', X'02', 11, 2),
            (32, 'ยาวเกินห้าตัว', X'03', 12, 3)",
    );
    p.same("SELECT count(*) FROM strict_items");

    // INSERT OR IGNORE skips CHECK and UNIQUE violations without aborting valid rows.
    p.run(
        "INSERT OR IGNORE INTO strict_items(id, code, body, age, delta) VALUES
            (40, 'ผ่าน1', X'aa', 20, -5),
            (41, 'ยาวเกินห้าตัว', X'bb', 21, 0),
            (42, 'ok', X'01020304050607', 22, 0),
            (43, 'ok', X'cc', 999, 0),
            (44, 'abcde', X'dd', 0, 5),
            (45, 'ผ่าน2', X'ee', 25, 42)",
    );

    // Embedded NUL byte in bound text: SQLite's length(text) counts characters only up to the first '\0'.
    let ok_nul = "กขคงจ\0ส่วนหลังไม่ถูกนับยาวเท่าไหร่ก็ได้".to_string();
    let bad_nul = "กขคงจฉ\0สั้น".to_string();
    p.c.execute(
        "INSERT INTO strict_items(id, code, age, delta) VALUES (50, ?1, 50, 0)",
        rusqlite::params![&ok_nul],
    )
    .unwrap();
    p.db.execute(
        "INSERT INTO strict_items(id, code, age, delta) VALUES (50, ?, 50, 0)",
        &[Value::Text(ok_nul)],
    )
    .unwrap();

    let e_sql = p.c.execute(
        "INSERT INTO strict_items(id, code, age, delta) VALUES (51, ?1, 51, 0)",
        rusqlite::params![&bad_nul],
    );
    let e_ours = p.db.execute(
        "INSERT INTO strict_items(id, code, age, delta) VALUES (51, ?, 51, 0)",
        &[Value::Text(bad_nul)],
    );
    assert!(e_sql.is_err() && e_ours.is_err(), "sql={e_sql:?} ours={e_ours:?}");

    // Exercise record encoding & integer decoding across all serial types (0..=9, 1-byte and 2-byte varint serials, <=16 cols and >16 cols).
    p.run(
        "CREATE TABLE serial_boundary (
            id INTEGER PRIMARY KEY,
            i0 INT, i1 INT, i8 INT, i9 INT,
            s8_min INT, s8_max INT,
            s16_min INT, s16_max INT,
            s24_min INT, s24_max INT,
            s32_min INT, s32_max INT,
            s48_min INT, s48_max INT,
            txt TEXT
        )",
    );
    let long_thai = "ทดสอบความยาวเกินห้าสิบแปดไบต์เพื่อให้หัวแถวใช้ varint สองไบต์พอดี";
    p.run(&format!(
        "INSERT INTO serial_boundary VALUES
            (1, 0, 1, 8, 9, -128, 127, -32768, 32767, -8388608, 8388607, -2147483648, 2147483647, -140737488355328, 140737488355327, '{long_thai}'),
            (2, -1, 2, -129, 128, -32769, 32768, -8388609, 8388608, -2147483649, 2147483648, -140737488355329, 140737488355328, -9223372036854775808, 9223372036854775807, 'สั้น')"
    ));
    p.same("SELECT * FROM serial_boundary ORDER BY id");
    p.same("SELECT sum(s8_min + s16_max + s24_max + s32_max) FROM serial_boundary");

    // 18-column table (> 16 columns fallback path in encode_into_buf).
    p.run(
        "CREATE TABLE wide18 (
            id INTEGER PRIMARY KEY,
            c1 INT, c2 INT, c3 INT, c4 INT, c5 INT, c6 INT, c7 INT, c8 INT, c9 INT,
            c10 INT, c11 INT, c12 INT, c13 INT, c14 INT, c15 INT, c16 TEXT, c17 REAL, c18 BLOB
        )",
    );
    p.run("INSERT INTO wide18 VALUES (1, 1,2,3,4,5,6,7,8,9, 10,11,12,13,14,15, 'กว้างสิบแปดคอลัมน์', 3.14159, X'deadbeef')");
    p.same("SELECT * FROM wide18");

    p.finish();
}

#[test]
fn wal_cached_shm_interleaved_writers_rollbacks_and_block_crossing() {
    let path = common::temp("fast-clone-wal-shm");
    let ext = Connection::open(&path).unwrap();
    ext.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE log (id INTEGER PRIMARY KEY, src TEXT NOT NULL, grp INT NOT NULL, payload TEXT);
         CREATE INDEX idx_log_grp ON log(grp);",
    )
    .unwrap();

    let db = Database::open_writable(&path).unwrap();

    // 1. Interleave 240 single-row commits on phai-sql with external rusqlite writes, rollbacks, errors, and checkpoints.
    let mut next_id = 1_i64;
    for step in 1..=240 {
        db.execute(
            "INSERT INTO log(id, src, grp, payload) VALUES (?, 'phai', ?, ?)",
            &[
                Value::Integer(next_id),
                Value::Integer(step % 7),
                Value::Text(format!("แถวที่-{next_id:05}")),
            ],
        )
        .unwrap();
        next_id += 1;

        if step % 20 == 0 {
            // Explicit rollback after dirtying table + index pages must leave cached shm & AppendHint consistent.
            db.execute("BEGIN", &[]).unwrap();
            db.execute(
                "INSERT INTO log(id, src, grp, payload) VALUES (?, 'rolled-back', 99, 'ต้องหายไป')",
                &[Value::Integer(next_id + 50_000)],
            )
            .unwrap();
            db.execute("ROLLBACK", &[]).unwrap();
        }

        if step % 25 == 0 {
            // Duplicate primary key error on autocommit must also roll back cleanly.
            let err = db.execute(
                "INSERT INTO log(id, src, grp, payload) VALUES (1, 'dup', 0, 'ซ้ำ')",
                &[],
            );
            assert!(err.is_err(), "expected PK conflict at step {step}");
        }

        if step % 30 == 0 {
            // External SQLite writer modifies the same WAL & -shm! phai-sql must detect hdr change and reload idx_block.
            ext.execute(
                "INSERT INTO log(id, src, grp, payload) VALUES (?1, 'sqlite', ?2, ?3)",
                rusqlite::params![next_id, step % 7, format!("จาก-sqlite-{next_id:05}")],
            )
            .unwrap();
            next_id += 1;
        }

        if step == 90 {
            let _: (i64, i64, i64) = ext
                .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .unwrap();
        }
        if step == 180 {
            let _: (i64, i64, i64) = ext
                .query_row("PRAGMA wal_checkpoint(RESTART)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .unwrap();
        }
    }

    // 2. Push > 4,200 WAL frames across block 0 (4,070 frames) into block 1 via single-row and batched commits.
    let big_pad = "ข".repeat(900); // ~2700 bytes per row -> 1 row per 4 KB page -> >1 frame per row
    db.execute("BEGIN", &[]).unwrap();
    for _ in 0..4300 {
        db.execute(
            "INSERT INTO log(id, src, grp, payload) VALUES (?, 'bulk-cross-block', ?, ?)",
            &[
                Value::Integer(next_id),
                Value::Integer(next_id % 11),
                Value::Text(big_pad.clone()),
            ],
        )
        .unwrap();
        next_id += 1;
    }
    db.execute("COMMIT", &[]).unwrap();

    // Follow up with more single-row commits while mx_frame is inside block 1 (> 4070).
    for _ in 0..25 {
        db.execute(
            "INSERT INTO log(id, src, grp, payload) VALUES (?, 'block1-single', 3, 'ต่อท้ายในบล็อกหนึ่ง')",
            &[Value::Integer(next_id)],
        )
        .unwrap();
        next_id += 1;
    }

    // Verify SQLite and phai-sql see the exact same count and rows before & after TRUNCATE checkpoint.
    let expected = next_id - 1;
    let c_ours = db.query("SELECT count(*) FROM log", &[]).unwrap().rows[0][0].clone();
    let c_sql: i64 = ext.query_row("SELECT count(*) FROM log", [], |r| r.get(0)).unwrap();
    assert_eq!(c_ours, Value::Integer(expected));
    assert_eq!(c_sql, expected);
    assert_eq!(
        common::rows_ours(&db, "SELECT id, src, grp FROM log WHERE id <= 300 ORDER BY id"),
        common::rows_sqlite(&ext, "SELECT id, src, grp FROM log WHERE id <= 300 ORDER BY id")
    );

    drop(ext);
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)", &[]).unwrap();
    drop(db);
    common::integrity(&path);
}

#[test]
fn update_leaf_split_cursor_continuation_matches_sqlite() {
    for wal in [false, true] {
        let p = Pair::new(if wal { "fast-clone-update-splits-wal" } else { "fast-clone-update-splits-journal" });
        if wal {
            p.c.execute_batch("PRAGMA journal_mode = WAL").unwrap();
            p.db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        }
        p.run(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, grp INT NOT NULL, pad TEXT NOT NULL);
             CREATE INDEX idx_items_grp ON items(grp);",
        );
        p.run("BEGIN");
        for i in 1..=6000 {
            p.run(&format!("INSERT INTO items VALUES ({i}, {}, 'สั้น')", i % 13));
        }
        p.run("COMMIT");

        // Expand every row from ~12 bytes to ~180 bytes: forces hundreds of consecutive leaf splits
        // and multi-level interior splits while the UPDATE cursor walks forward without root re-seeks!
        let expand = "กขคงจฉชซฌญฎฏฐฑฒณดตถทธนบปผฝพฟภมยรลวศษสหฬอฮ";
        p.run(&format!(
            "UPDATE items SET pad = printf('%06d', id) || '-{expand}-' || printf('%06d', grp)"
        ));
        p.same("SELECT count(*), min(id), max(id), sum(grp) FROM items");

        // Update a subset that splits again, then shrink back.
        p.run(&format!(
            "UPDATE items SET grp = (grp + 1) % 13, pad = pad || '-{expand}' WHERE id % 3 = 0"
        ));
        p.run("UPDATE items SET pad = 'ย่อ-' || id WHERE id % 2 = 0");
        p.run("DELETE FROM items WHERE id % 5 = 0");
        p.same("SELECT count(*), sum(id), sum(grp) FROM items");
        p.finish();
    }
}

#[test]
fn server_strict_checks_and_errors_over_mysql_protocol() {
    let bin = std::env::var("PHAI_MYSQL")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"D:\DesktopServer\mysql80\bin\mysql.exe"));
    if !bin.exists() {
        eprintln!("no mysql.exe here: skipped");
        return;
    }

    let dir = std::env::temp_dir()
        .join("phai-sql-tests")
        .join(format!("{}-fast-clone-server", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "fast-123").unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());

    let run_mysql = |db: Option<&str>, sql: &str| -> Result<String, String> {
        let mut cmd = Command::new(&bin);
        cmd.args([
            "--protocol=TCP",
            "--get-server-public-key",
            "-h",
            "127.0.0.1",
            "-P",
            &port.to_string(),
            "-u",
            "phai",
            "--password=fast-123",
            "--batch",
            "--default-character-set=utf8mb4",
        ]);
        if let Some(d) = db {
            cmd.args(["-D", d]);
        }
        cmd.args(["-e", sql]);
        let out = cmd.output().unwrap();
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    };

    run_mysql(None, "CREATE DATABASE fastdb").unwrap();
    run_mysql(
        Some("fastdb"),
        "CREATE TABLE products (
            id INT AUTO_INCREMENT PRIMARY KEY,
            sku VARCHAR(5) NOT NULL,
            qty TINYINT UNSIGNED NOT NULL,
            delta TINYINT NOT NULL,
            raw TINYBLOB,
            KEY idx_sku (sku)
        )",
    )
    .unwrap();

    // Valid single-row commits (including 5 Thai characters = 15 UTF-8 bytes inside VARCHAR(5)).
    for i in 1..=25 {
        let sku = if i % 2 == 0 { "กขคงจ".to_string() } else { format!("S{i:04}") };
        run_mysql(
            Some("fastdb"),
            &format!("INSERT INTO products(sku, qty, delta, raw) VALUES ('{sku}', {}, {}, 'ok')", i * 10, i - 13),
        )
        .unwrap();
    }

    // Error 1406: VARCHAR(5) overflow (ASCII 6 chars and Thai 6 chars) and TINYBLOB (> 255 bytes) overflow.
    let err_ascii = run_mysql(
        Some("fastdb"),
        "INSERT INTO products(sku, qty, delta) VALUES ('ABCDEF', 1, 0)",
    )
    .unwrap_err();
    assert!(err_ascii.contains("1406"), "expected 1406, got: {err_ascii}");

    let err_thai = run_mysql(
        Some("fastdb"),
        "INSERT INTO products(sku, qty, delta) VALUES ('กขคงจฉ', 1, 0)",
    )
    .unwrap_err();
    assert!(err_thai.contains("1406"), "expected 1406, got: {err_thai}");

    let big_blob = "a".repeat(256);
    let err_blob = run_mysql(
        Some("fastdb"),
        &format!("INSERT INTO products(sku, qty, delta, raw) VALUES ('ok', 1, 0, '{big_blob}')"),
    )
    .unwrap_err();
    assert!(err_blob.contains("1406"), "expected 1406, got: {err_blob}");

    // Error 1264: TINYINT UNSIGNED > 255, < 0, and signed TINYINT < -128.
    for bad_sql in [
        "INSERT INTO products(sku, qty, delta) VALUES ('ok', 256, 0)",
        "INSERT INTO products(sku, qty, delta) VALUES ('ok', -1, 0)",
        "INSERT INTO products(sku, qty, delta) VALUES ('ok', 10, -129)",
        "INSERT INTO products(sku, qty, delta) VALUES ('ok', 10, 128)",
    ] {
        let err = run_mysql(Some("fastdb"), bad_sql).unwrap_err();
        assert!(err.contains("1264"), "expected 1264 for `{bad_sql}`, got: {err}");
    }

    let out = run_mysql(Some("fastdb"), "SELECT COUNT(*) AS n FROM products").unwrap();
    assert_eq!(out, "n\n25\n");

    let db_file: &Path = &dir.join("fastdb.phdb");
    common::integrity(db_file);
}
