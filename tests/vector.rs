//! Vectors for retrieval (blueprint stage 7): the vec_* functions, exact nearest-neighbour
//! search checked against a brute force in Rust, the file still SQLite's, and retrieval that
//! keeps to the reader's rights (an AI connection gets the private column masked).

mod common;
use common::temp;
use phai_sql::{Database, Role, Value};

/// A fixed sequence of vectors (an LCG), so the test is the same every time.
fn vectors(n: usize, d: usize, seed: u64) -> Vec<Vec<f32>> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            (0..d)
                .map(|_| {
                    s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    ((s >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0) as f32
                })
                .collect()
        })
        .collect()
}

fn blob(v: &[f32]) -> Value {
    Value::Blob(v.iter().flat_map(|f| f.to_le_bytes()).collect())
}

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum();
    let na: f64 = a.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
    1.0 - dot / (na * nb)
}

#[test]
fn functions() {
    let db = Database::in_memory().unwrap();
    let r = db.query("SELECT vec_length(vec_f32('[1, 2.5, -3]')), vec_to_json(vec_f32('[1, 2.5, -3]')), hex(vec_f32('[1]')), vec_dot('[1,2,3]', '[4,5,6]'), vec_distance_l2('[0,0]', '[3,4]'), vec_distance_cosine('[1,0]', '[0,1]'), vec_distance_cosine('[1,0]', '[0,0]'), vec_to_json(vec_normalize('[3,4]'))", &[]).unwrap();
    assert_eq!(
        r.rows[0],
        vec![Value::Integer(3), Value::Text("[1.0,2.5,-3.0]".into()), Value::Text("0000803F".into()), Value::Real(32.0), Value::Real(5.0), Value::Real(1.0), Value::Null, Value::Text("[0.6,0.8]".into())]
    );
    assert_eq!(db.query("SELECT vec_dot(NULL, '[1]'), vec_length(NULL)", &[]).unwrap().rows[0], vec![Value::Null, Value::Null]);
    for bad in ["SELECT vec_dot('[1,2]', '[1]')", "SELECT vec_length(x'0102')", "SELECT vec_length('[1, nope]')", "SELECT vec_length(5)", "SELECT vec_dot('[1]')", "SELECT vec_length('[1e999]')"] {
        assert!(db.query(bad, &[]).is_err(), "{bad}");
    }
}

#[test]
fn exact_nearest_neighbours() {
    let p = temp("vector-search");
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE doc(id INTEGER PRIMARY KEY, emb BLOB)", &[]).unwrap();
    let vs = vectors(3000, 64, 7);
    db.execute("BEGIN", &[]).unwrap();
    for (i, v) in vs.iter().enumerate() {
        db.execute("INSERT INTO doc VALUES (?, ?)", &[Value::Integer(i as i64 + 1), blob(v)]).unwrap();
    }
    db.execute("COMMIT", &[]).unwrap();
    for q in vectors(5, 64, 99) {
        let got: Vec<i64> = db
            .query("SELECT id FROM doc ORDER BY vec_distance_cosine(emb, ?) LIMIT 10", &[blob(&q)])
            .unwrap()
            .rows
            .iter()
            .map(|r| match r[0] {
                Value::Integer(i) => i,
                _ => -1,
            })
            .collect();
        let mut want: Vec<(f64, i64)> = vs.iter().enumerate().map(|(i, v)| (cosine(v, &q), i as i64 + 1)).collect();
        want.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert_eq!(got, want.iter().take(10).map(|w| w.1).collect::<Vec<_>>());
    }
    drop(db);
    // The file is SQLite's: the vectors are BLOBs it reads as they are.
    let c = rusqlite::Connection::open(&p).unwrap();
    let (n, bytes): (i64, i64) = c.query_row("SELECT count(*), sum(length(emb)) FROM doc", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((n, bytes), (3000, 3000 * 64 * 4));
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
}

#[test]
fn retrieval_keeps_to_the_readers_rights() {
    let p = temp("vector-rag");
    let secrets = ["เงินเดือน 85000", "โรคประจำตัว เบาหวาน", "บัญชี 123-4-56789-0"];
    {
        let db = Database::create(&p).unwrap();
        db.execute(
            "CREATE TABLE chunk(id INTEGER PRIMARY KEY, doc TEXT, body TEXT, note TEXT, emb BLOB);
             CREATE TABLE _phai_columns(\"table\" TEXT, \"column\" TEXT, label TEXT, mask TEXT);
             INSERT INTO _phai_columns VALUES ('chunk', 'note', 'secret', NULL);",
            &[],
        )
        .unwrap();
        let bodies = ["ร้านเปิดเก้าโมงเช้า ปิดสองทุ่ม", "ส่งของฟรีเมื่อซื้อครบห้าร้อยบาท", "คืนสินค้าได้ภายในเจ็ดวัน", "ร้านปิดทุกวันจันทร์"];
        let embs = vectors(4, 16, 3);
        for (i, b) in bodies.iter().enumerate() {
            db.execute("INSERT INTO chunk VALUES (?, 'คู่มือร้าน', ?, ?, ?)", &[Value::Integer(i as i64 + 1), Value::Text((*b).into()), Value::Text(secrets[i % 3].into()), blob(&embs[i])]).unwrap();
        }
    }
    let db = Database::open_writable(&p).unwrap();
    db.set_role(Role::Ai);
    let q = blob(&vectors(1, 16, 3)[0]);
    // The nearest chunks, with the private column asked for: it comes back masked.
    let r = db.query("SELECT id, body, note FROM chunk ORDER BY vec_distance_cosine(emb, ?) LIMIT 3", &[q.clone()]).unwrap();
    assert_eq!(r.rows.len(), 3);
    assert_eq!(r.rows[0][0], Value::Integer(1), "the vector itself is nearest");
    for row in &r.rows {
        let shown = format!("{row:?}");
        assert!(secrets.iter().all(|s| !shown.contains(s)), "a secret came back: {shown}");
    }
    // Searching by the private column is refused, not answered.
    assert!(db.query("SELECT id FROM chunk WHERE note LIKE '%85000%'", &[]).is_err());
    // Hybrid ranking (reciprocal rank fusion) of a keyword match and the vector order, in SQL.
    let fused = db
        .query(
            "WITH v AS (SELECT id, row_number() OVER (ORDER BY vec_distance_cosine(emb, ?1)) AS r FROM chunk),
                  k AS (SELECT id, row_number() OVER (ORDER BY length(body)) AS r FROM chunk WHERE body LIKE '%' || ?2 || '%')
             SELECT c.id, c.body FROM (SELECT id, r FROM v UNION ALL SELECT id, r FROM k) x JOIN chunk c ON c.id = x.id
             GROUP BY c.id ORDER BY sum(1.0 / (60 + x.r)) DESC, c.id LIMIT 2",
            &[q, Value::Text("ปิด".into())],
        )
        .unwrap();
    assert_eq!(fused.rows.len(), 2);
    assert!(fused.rows.iter().all(|r| matches!(&r[1], Value::Text(t) if t.contains("ปิด"))), "{:?}", fused.rows);
}

