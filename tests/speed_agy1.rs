//! Side-by-side differential tests against SQLite for the `speed-agy1` fast paths:
//! - `FastInsertPlan` + `AppendHint` + sorted `CREATE [UNIQUE] INDEX`
//! - One-pass leaf `DELETE` (`delete_fast_compiled`), leaf emptying, overflow freeing, cached
//!   `FastUpdatePlan` / `FastDeletePlan`, statement undo inside `BEGIN`, and `phai_safe_mode`
//! - `for_each_table_row`, `RawPred` (`Cmp` + `Like`), fused raw single-table aggregates,
//!   `FlatOp::Substr`, `GroupHashTable` (`5 == 5.0`, `-0.0 == 0`, `NOCASE`, `RTRIM`), and Top-N
//!   raw `order[0]` sort pre-filtering.

mod common;
use common::{integrity, Pair};
use phai_sql::Value;

#[test]
fn fast_insert_and_sorted_create_index_match_sqlite() {
    let p = Pair::new("agy1-fast-insert");
    p.run(
        "CREATE TABLE items(
            id INTEGER PRIMARY KEY,
            code TEXT NOT NULL UNIQUE,
            price REAL CHECK (price >= 0),
            qty INT DEFAULT 10,
            tag TEXT COLLATE NOCASE
        )",
    );
    p.run("CREATE INDEX items_tag_price ON items(tag COLLATE NOCASE, price DESC)");

    // Mix parameterized single-row inserts, out-of-order explicit rowids, NULL rowids, and OR IGNORE.
    p.c.execute_batch("BEGIN").unwrap();
    p.db.execute("BEGIN", &[]).unwrap();
    for i in 1..=1500i64 {
        let code = format!("C-{i:04}");
        let price = if i % 4 == 0 { (i / 4) as f64 } else { i as f64 * 0.25 };
        let tag = if i % 5 == 0 { format!("ไทย-{i}") } else { format!("Tag-{}", i % 37) };
        p.c.execute(
            "INSERT INTO items(code, price, tag) VALUES (?1, ?2, ?3)",
            rusqlite::params![code, price, tag],
        )
        .unwrap();
        p.db.execute(
            "INSERT INTO items(code, price, tag) VALUES (?, ?, ?)",
            &[Value::Text(code), Value::Real(price), Value::Text(tag)],
        )
        .unwrap();
    }
    // Out-of-order explicit rowid, followed by automatic rowid (exercises AppendHint reset & recovery).
    p.run("INSERT INTO items(id, code, price, qty, tag) VALUES (5000, 'C-5000', 12.0, 3, 'jump')");
    p.run("INSERT INTO items(id, code, price, qty, tag) VALUES (2000, 'C-2000', 8.5, 4, 'back')");
    p.run("INSERT INTO items(code, price, qty, tag) VALUES ('C-5001', 99.0, 7, 'after')");
    // Duplicate UNIQUE key & failing CHECK: OR IGNORE skips, plain INSERT errors identically.
    p.run("INSERT OR IGNORE INTO items(code, price, tag) VALUES ('C-0010', 1.0, 'dup')");
    p.run("INSERT OR IGNORE INTO items(code, price, tag) VALUES ('C-9999', -5.0, 'neg')");
    p.run("INSERT INTO items(code, price, tag) VALUES ('C-0010', 1.0, 'dup')");
    p.run("INSERT INTO items(code, price, tag) VALUES ('C-9999', -5.0, 'neg')");
    p.c.execute_batch("COMMIT").unwrap();
    p.db.execute("COMMIT", &[]).unwrap();

    // Sorted CREATE INDEX and failing CREATE UNIQUE INDEX on duplicate values.
    p.run("CREATE INDEX items_qty_code ON items(qty DESC, code)");
    p.run("CREATE UNIQUE INDEX items_dup_fail ON items(qty)");
    p.run("CREATE UNIQUE INDEX items_code2 ON items(code)");

    // STRICT table checks through FastInsertPlan.
    p.run("CREATE TABLE s(id INTEGER PRIMARY KEY, a INT, b REAL, c TEXT) STRICT");
    p.db.execute("INSERT INTO s(a, b, c) VALUES (?, ?, ?)", &[Value::Real(42.0), Value::Integer(7), Value::Text("ok".into())]).unwrap();
    p.c.execute("INSERT INTO s(a, b, c) VALUES (?1, ?2, ?3)", rusqlite::params![42.0f64, 7i64, "ok"]).unwrap();
    assert!(p.db.execute("INSERT INTO s(a, b, c) VALUES (?, ?, ?)", &[Value::Text("bad".into()), Value::Real(1.0), Value::Text("x".into())]).is_err());
    assert!(p.c.execute("INSERT INTO s(a, b, c) VALUES (?1, ?2, ?3)", rusqlite::params!["bad", 1.0f64, "x"]).is_err());

    p.same("SELECT count(*), sum(price), avg(price), sum(qty) FROM items");
    p.same("SELECT id, code, tag FROM items WHERE tag = 'tag-12' ORDER BY price DESC, id LIMIT 15");
    p.finish();
}

#[test]
fn one_pass_delete_overflows_leaf_emptying_and_cached_dml() {
    let p = Pair::new("agy1-fast-delete");
    p.run("CREATE TABLE docs(id INTEGER PRIMARY KEY, cat TEXT, score REAL, body TEXT)");
    p.run("CREATE INDEX docs_cat ON docs(cat, score DESC)");
    p.run(
        "INSERT INTO docs(cat, score, body)
         WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 6000)
         SELECT 'cat-' || (i % 25),
                CASE WHEN i % 3 = 0 THEN i * 1.0 ELSE i * 0.5 END,
                CASE WHEN i % 97 = 0 THEN printf('%05000d', i) ELSE 'ย่อหน้า-' || i END
         FROM c",
    );

    // Point deletes & updates in a loop (exercises cached FastUpdatePlan & FastDeletePlan + DirectEval reuse).
    p.c.execute_batch("BEGIN").unwrap();
    p.db.execute("BEGIN", &[]).unwrap();
    for id in [10i64, 97, 194, 500, 999999] {
        p.c.execute("UPDATE docs SET score = score + 1.5 WHERE id = ?1", [id]).unwrap();
        p.db.execute("UPDATE docs SET score = score + 1.5 WHERE id = ?", &[Value::Integer(id)]).unwrap();
    }
    for id in [11i64, 97, 291, 888888] {
        p.c.execute("DELETE FROM docs WHERE id = ?1", [id]).unwrap();
        p.db.execute("DELETE FROM docs WHERE id = ?", &[Value::Integer(id)]).unwrap();
    }
    p.c.execute_batch("COMMIT").unwrap();
    p.db.execute("COMMIT", &[]).unwrap();

    // Contiguous multi-leaf delete (empties many non-root table leaves + frees overflow chains!).
    p.run("DELETE FROM docs WHERE id >= 1200 AND id <= 4200");
    // Rowid-modulo scan delete.
    p.run("DELETE FROM docs WHERE id % 5 = 0");
    // Payload-filter scan delete.
    p.run("DELETE FROM docs WHERE cat = 'cat-3' AND score > 500");

    // Statement-level undo inside an explicit transaction when a cached UPDATE hits a constraint.
    p.run("CREATE TABLE u(id INTEGER PRIMARY KEY, v INT NOT NULL CHECK (v < 100))");
    p.run("INSERT INTO u(v) VALUES (10), (20), (95)");
    p.run("BEGIN");
    p.run("UPDATE u SET v = v + 1");
    p.run("UPDATE u SET v = v + 10"); // fails on row 3 (96 + 10 = 106 >= 100): must undo rows 1 & 2!
    p.run("COMMIT");

    // Safe mode must still refuse unqualified UPDATE / DELETE even when plans are cached: both
    // statements run once first (and are rolled back), so their plans are kept.
    p.run("BEGIN");
    p.run("UPDATE u SET v = 1");
    p.run("DELETE FROM u");
    p.run("ROLLBACK");
    p.db.execute("PRAGMA phai_safe = on", &[]).unwrap();
    assert!(p.db.execute("DELETE FROM u", &[]).is_err());
    assert!(p.db.execute("UPDATE u SET v = 1", &[]).is_err());
    p.db.set_safe_mode(false);

    p.same("SELECT count(*), sum(score) FROM docs");
    p.same("SELECT id, cat, length(body) FROM docs WHERE cat = 'cat-7' ORDER BY score DESC, id LIMIT 25");
    p.same("SELECT id, v FROM u ORDER BY id");
    integrity(&p.ours);
    p.finish();
}

#[test]
fn raw_like_fused_aggs_hash_group_by_and_top_n_sort_match_sqlite() {
    let p = Pair::new("agy1-select-fast");
    p.run("CREATE TABLE sales(id INTEGER PRIMARY KEY, day TEXT, item TEXT, price REAL, qty INT, extra)");
    p.run(
        "INSERT INTO sales(day, item, price, qty, extra)
         WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 8000)
         SELECT printf('2026-%02d-%02d', 1 + (i % 12), 1 + (i % 28)),
                CASE
                    WHEN i % 7 = 0 THEN 'ข้าวหอมมะลิ-' || i
                    WHEN i % 5 = 0 THEN 'Tea-' || i
                    WHEN i % 11 = 0 THEN NULL
                    ELSE 'item-' || (i % 40)
                END,
                CASE WHEN i % 4 = 0 THEN (i / 4) * 1.0 WHEN i % 13 = 0 THEN NULL ELSE i * 0.25 END,
                i % 20,
                CASE
                    WHEN i % 6 = 0 THEN (i % 5)
                    WHEN i % 6 = 1 THEN (i % 5) * 1.0
                    WHEN i % 6 = 2 THEN -0.0
                    WHEN i % 6 = 3 THEN 'AbC  '
                    WHEN i % 6 = 4 THEN 'abc'
                    ELSE NULL
                END
         FROM c",
    );
    // Add a column with a non-NULL default so older rows exercise short-record defaults in WHERE/SELECT!
    p.run("ALTER TABLE sales ADD COLUMN bonus INT DEFAULT 7");
    p.run("INSERT INTO sales(day, item, price, qty, extra, bonus) VALUES ('2026-03-99', 'ข้าวเหนียว', 5000.0, 9, 0.0, 2)");

    for q in [
        // Fused raw single-table aggregates (including all-whole-real subset and filtered count(*))
        "SELECT count(*) FROM sales WHERE price > 500 AND day LIKE '2026-03%'",
        "SELECT count(*) FROM sales WHERE item NOT LIKE '%tea%' AND qty >= 5",
        "SELECT count(*) FROM sales WHERE bonus = 7 AND day LIKE '%-15'",
        "SELECT count(*), count(price), sum(price), avg(price), total(price), min(price), max(price), sum(qty) FROM sales",
        "SELECT count(*), sum(price), avg(price) FROM sales WHERE price > 1000 AND day LIKE '2026-1%'",
        // FlatOp::Substr (ASCII, Thai UTF-8, negative start & length) + Hash GROUP BY
        "SELECT substr(day, 1, 7) AS m, count(*), sum(price), avg(qty) FROM sales GROUP BY m ORDER BY m",
        "SELECT substr(item, 1, 4) AS pfx, substr(item, -3, 2) AS tail, count(*) FROM sales GROUP BY pfx, tail ORDER BY pfx, tail LIMIT 40",
        // SQLite numeric/collation equivalence in GROUP BY (`5 == 5.0`, `-0.0 == 0 == 0.0`, NOCASE, RTRIM)
        "SELECT count(*), sum(qty) FROM sales GROUP BY extra ORDER BY 1 DESC, 2 DESC",
        "SELECT lower(extra), count(*) FROM sales WHERE typeof(extra) = 'text' GROUP BY extra COLLATE NOCASE ORDER BY 1",
        "SELECT trim(extra), count(*) FROM sales WHERE typeof(extra) = 'text' GROUP BY extra COLLATE RTRIM ORDER BY 1",
        // Bare representative column with and without min/max
        "SELECT substr(day, 1, 7) AS m, max(price), id FROM sales GROUP BY m ORDER BY m",
        "SELECT substr(day, 1, 7) AS m, min(price), id FROM sales WHERE price IS NOT NULL GROUP BY m ORDER BY m",
        // Top-N sort with raw `order[0]` pre-filter (DESC, ASC, NULLS FIRST, NULLS LAST, ties, OFFSET)
        "SELECT id, item, price FROM sales ORDER BY price DESC, id ASC LIMIT 10",
        "SELECT id, item, price FROM sales ORDER BY price DESC NULLS FIRST, id ASC LIMIT 15",
        "SELECT id, item, price FROM sales ORDER BY price ASC, id DESC LIMIT 12 OFFSET 5",
        "SELECT id, item, price FROM sales ORDER BY price DESC LIMIT 10",
        "SELECT id, bonus, price FROM sales ORDER BY bonus ASC, id DESC LIMIT 10",
    ] {
        p.same(q);
    }

    // Parameterized raw predicates (`Cmp` + `Like`)
    let ours = p
        .db
        .query(
            "SELECT count(*), sum(price) FROM sales WHERE price > ? AND day LIKE ?",
            &[Value::Real(300.0), Value::Text("2026-05%".into())],
        )
        .unwrap();
    let (sc, ss): (i64, Option<f64>) = p
        .c
        .query_row(
            "SELECT count(*), sum(price) FROM sales WHERE price > ?1 AND day LIKE ?2",
            rusqlite::params![300.0f64, "2026-05%"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(ours.rows[0][0], Value::Integer(sc));
    assert_eq!(ours.rows[0][1], ss.map_or(Value::Null, Value::Real));

    p.finish();
}

/// Another program (SQLite here) drops a table and makes new ones between two runs of the same
/// statement: the plan phai-sql kept for that statement points at the old root page, which the
/// new table `u` now has. The statement must see the schema as the file holds it.
#[test]
fn cached_plans_see_another_programs_schema_change() {
    let dir = std::env::temp_dir().join(format!("phai-agy1-stale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cases = [("insert", "INSERT INTO t VALUES (?, ?)"), ("update", "UPDATE t SET b = ? WHERE a = ?"), ("delete", "DELETE FROM t WHERE a = ?")];
    for (name, sql) in cases {
        let path = dir.join(format!("{name}.db"));
        let ours = phai_sql::Database::create(&path).unwrap();
        ours.execute("CREATE TABLE t(a, b)", &[]).unwrap();
        ours.execute("INSERT INTO t VALUES (1, 'old'), (2, 'old')", &[]).unwrap();
        let run = |k: i64| -> usize {
            let params: Vec<Value> = match name {
                "insert" => vec![Value::Integer(k), Value::Text("ours".into())],
                "update" => vec![Value::Text("ours".into()), Value::Integer(k)],
                _ => vec![Value::Integer(k)],
            };
            ours.execute(sql, &params).unwrap()
        };
        // Twice, so the second run takes the kept plan.
        run(10);
        run(2);
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch("DROP TABLE t; CREATE TABLE u(a, b); INSERT INTO u VALUES (1, 'u'); CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 't')").unwrap();
        }
        run(1);
        drop(ours);
        let c = rusqlite::Connection::open(&path).unwrap();
        let rows = |q: &str| -> Vec<(i64, String)> { c.prepare(q).unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect() };
        let u = rows("SELECT a, b FROM u ORDER BY rowid");
        let t = rows("SELECT a, b FROM t ORDER BY rowid");
        drop(c);
        assert_eq!(u, vec![(1, "u".to_string())], "{name}: the new table u was written to");
        let want_t = match name {
            "insert" => vec![(1, "t".to_string()), (1, "ours".to_string())],
            "update" => vec![(1, "ours".to_string())],
            _ => vec![],
        };
        assert_eq!(t, want_t, "{name}: t");
        integrity(&path);
    }
}
