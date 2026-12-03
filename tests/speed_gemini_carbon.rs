mod common;

use common::Pair;
use phai_sql::Value;

#[test]
fn count_star_and_leaf_index_ranges_match_sqlite() {
    let p = Pair::new("gemini-carbon-index-ranges");
    p.run(
        "CREATE TABLE items(id INTEGER PRIMARY KEY, grp INT, name TEXT, price REAL, note TEXT DEFAULT 'ok');
         CREATE INDEX idx_name ON items(name);
         CREATE INDEX idx_grp_name ON items(grp, name);
         CREATE INDEX idx_desc ON items(grp DESC, name);",
    );
    p.run("BEGIN");
    for i in 1..=2500 {
        let grp = if i % 17 == 0 { "NULL".to_string() } else { (i % 5).to_string() };
        let name = if i % 23 == 0 {
            "NULL".to_string()
        } else {
            format!("'สินค้า-{:04}'", (i * 37) % 600)
        };
        let price = (i % 100) as f64 * 1.25;
        p.run(&format!("INSERT INTO items(id, grp, name, price) VALUES ({i}, {grp}, {name}, {price})"));
    }
    p.run("COMMIT");

    // Unbounded count(*): covering index, NOT INDEXED, INDEXED BY, empty and non-empty.
    p.same("SELECT count(*) FROM items");
    p.same("SELECT count(*) FROM items NOT INDEXED");
    p.same("SELECT count(*) FROM items INDEXED BY idx_name");
    p.same("SELECT count(*) FROM items INDEXED BY idx_grp_name");
    p.same("SELECT name, count(*) FROM items");

    // Index ranges spanning 0 rows, < 4 rows, single leaf, and many leaves, inclusive & exclusive, with NULLs.
    for q in [
        "SELECT count(*) FROM items WHERE name >= 'สินค้า-0000' AND name <= 'สินค้า-9999'",
        "SELECT count(*) FROM items WHERE name > 'สินค้า-0100' AND name < 'สินค้า-0450'",
        "SELECT count(*) FROM items WHERE name >= 'สินค้า-0100' AND name <= 'สินค้า-0450'",
        "SELECT count(*) FROM items WHERE name > 'สินค้า-0200' AND name < 'สินค้า-0202'",
        "SELECT count(*) FROM items WHERE name >= 'สินค้า-0200' AND name <= 'สินค้า-0200'",
        "SELECT count(*) FROM items WHERE name > 'สินค้า-0999'",
        "SELECT count(*) FROM items WHERE name < 'สินค้า-0050'",
        "SELECT count(*) FROM items WHERE name <= 'สินค้า-0005'",
        "SELECT count(*) FROM items WHERE grp = 2 AND name >= 'สินค้า-0050' AND name < 'สินค้า-0400'",
        "SELECT count(*) FROM items WHERE grp = 2 AND name > 'สินค้า-0050' AND name <= 'สินค้า-0055'",
        "SELECT count(*) FROM items WHERE grp = 2",
        "SELECT count(*) FROM items WHERE grp = 99",
        // Non-count covering and table-lookup index scans with LIMIT and full range:
        "SELECT id, name FROM items WHERE name >= 'สินค้า-0120' AND name < 'สินค้า-0320'",
        "SELECT id, name, price FROM items WHERE name > 'สินค้า-0120' AND name <= 'สินค้า-0180' LIMIT 15",
        "SELECT id, grp, name, price FROM items WHERE grp = 3 AND name >= 'สินค้า-0010' AND name <= 'สินค้า-0500'",
    ] {
        p.same(q);
    }

    p.finish();
}

#[test]
fn fast_rowid_decode_and_reused_buffers_match_sqlite() {
    let p = Pair::new("gemini-carbon-rowid-decode");
    p.run("CREATE TABLE docs(id INTEGER PRIMARY KEY, title TEXT, body BLOB, score REAL)");
    let big_text = "กขคงจฉชซ".repeat(700); // > 4096 bytes: spills to overflow page and tests >4KB scratch shrink!
    let big_blob = vec![0xab_u8; 6000];
    p.c.execute(
        "INSERT INTO docs VALUES (1, ?1, ?2, 10), (2, 'สั้น', X'0102', 2.5), (100, 'ร้อย', NULL, 99.0)",
        rusqlite::params![&big_text, &big_blob],
    )
    .unwrap();
    p.db.execute(
        "INSERT INTO docs VALUES (1, ?, ?, 10), (2, 'สั้น', X'0102', 2.5), (100, 'ร้อย', NULL, 99.0)",
        &[Value::Text(big_text), Value::Blob(big_blob)],
    )
    .unwrap();

    // Add a column with a DEFAULT after rows already exist on disk.
    p.run("ALTER TABLE docs ADD COLUMN tag TEXT DEFAULT 'ใหม่'");

    for id in [0, 1, 2, 3, 100, -5] {
        let sql = "SELECT title, score, tag FROM docs WHERE id = ?";
        let r_ours = p.db.query(sql, &[Value::Integer(id)]).unwrap().rows;
        let mut st = p.c.prepare("SELECT title, score, tag FROM docs WHERE id = ?1").unwrap();
        let r_sql: Vec<(String, f64, String)> = st
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(r_ours.len(), r_sql.len());
        if let Some(row) = r_ours.first() {
            assert_eq!(row[0], Value::Text(r_sql[0].0.clone()));
            assert_eq!(row[1], Value::Real(r_sql[0].1));
            assert_eq!(row[2], Value::Text(r_sql[0].2.clone()));
        }
    }

    // Contiguous SELECT * slice projection & IN list rowid lookups.
    p.same("SELECT * FROM docs WHERE id IN (1, 2, 50, 100)");
    p.same("SELECT * FROM docs");

    // Batch index updates & deletes across > 256 KB of index entries.
    p.run("CREATE INDEX idx_docs_title ON docs(title)");
    p.run("BEGIN");
    for i in 200..=12_200 {
        p.run(&format!("INSERT INTO docs(id, title, score) VALUES ({i}, 'รายการที่-{i:06}-ข้อความยาวพอประมาณ', {i})"));
    }
    p.run("COMMIT");
    p.run("UPDATE docs SET title = title || '-แก้' WHERE id % 2 = 0");
    p.run("DELETE FROM docs WHERE id % 3 = 0");
    p.same("SELECT count(*) FROM docs");
    p.same("SELECT count(*) FROM docs NOT INDEXED");
    p.finish();
}
