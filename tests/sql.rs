//! Stage 2's referee: the same SELECT run by phai-database and by real SQLite on the same file
//! must give the same column names and the same rows, value for value and bit for bit.

use phai_database::{Database, Value};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::OnceLock;

fn shop() -> &'static PathBuf {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let dir = std::env::temp_dir().join("phai-database-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(format!("{}-sql-shop.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let c = Connection::open(&p).unwrap();
        c.execute_batch(
            "PRAGMA page_size = 1024;
             CREATE TABLE people(id INTEGER PRIMARY KEY, name TEXT COLLATE NOCASE, age INTEGER, score REAL, city TEXT, note, data BLOB);
             CREATE TABLE orders(id INTEGER PRIMARY KEY, person_id INTEGER, amount REAL, day TEXT, qty INTEGER, code VARCHAR(10));
             CREATE TABLE codes(k TEXT PRIMARY KEY, label TEXT) WITHOUT ROWID;
             CREATE TABLE empty(a, b);
             CREATE INDEX people_city ON people(city);
             CREATE INDEX people_name ON people(name);
             CREATE INDEX people_note ON people(note);
             CREATE INDEX orders_person ON orders(person_id);
             CREATE INDEX orders_day_qty ON orders(day, qty);
             CREATE VIEW big_orders AS SELECT o.id, p.name, o.amount FROM orders o JOIN people p ON p.id = o.person_id WHERE o.amount > 500;
             CREATE VIEW cities(city, n) AS SELECT city, count(*) FROM people GROUP BY city;",
        )
        .unwrap();
        let names = ["อันดา", "สมชาย", "สมหญิง", "anda", "Anda", "ANDA", "Bob", "bob", "ชาวโลก", "", "O'Brien", "Zoë"];
        let cities = ["กรุงเทพ", "เชียงใหม่", "Bangkok", "bangkok", "ขอนแก่น"];
        let notes: [Box<dyn Fn(i64) -> rusqlite::types::Value>; 6] = [
            Box::new(|i| rusqlite::types::Value::Integer(i * 3 - 100)),
            Box::new(|i| rusqlite::types::Value::Text(format!("{}", i % 17))),
            Box::new(|i| rusqlite::types::Value::Text(format!("{}.5", i % 9))),
            Box::new(|i| rusqlite::types::Value::Text(format!("abc{}", i % 5))),
            Box::new(|_| rusqlite::types::Value::Null),
            Box::new(|i| rusqlite::types::Value::Real(i as f64 / 4.0)),
        ];
        c.execute_batch("BEGIN").unwrap();
        for i in 1..=300i64 {
            let name: Option<String> = if i % 23 == 0 { None } else { Some(format!("{}{}", names[(i % 12) as usize], if i % 3 == 0 { String::new() } else { (i % 7).to_string() })) };
            let age: Option<i64> = if i % 19 == 0 { None } else { Some(15 + (i * 7) % 60) };
            let score: Option<f64> = if i % 13 == 0 { None } else { Some(((i * 37) % 1000) as f64 / 8.0) };
            let city: Option<&str> = if i % 29 == 0 { None } else { Some(cities[(i % 5) as usize]) };
            let data: Option<Vec<u8>> = if i % 4 == 0 { Some(vec![(i % 128) as u8; (i % 5) as usize]) } else { None };
            c.execute("INSERT INTO people VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![i, name, age, score, city, notes[(i % 6) as usize](i), data]).unwrap();
        }
        for i in 1..=900i64 {
            let person: Option<i64> = if i % 31 == 0 { None } else { Some((i * 13) % 320 + 1) };
            let day = format!("2026-{:02}-{:02}", (i % 12) + 1, (i % 28) + 1);
            c.execute(
                "INSERT INTO orders VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![i, person, ((i * 7919) % 100000) as f64 / 100.0, day, (i % 9) as i64 - 1, format!("C{:03}", i % 40)],
            )
            .unwrap();
        }
        for i in 0..40 {
            c.execute("INSERT INTO codes VALUES (?1, ?2)", params![format!("C{:03}", i), format!("รหัส {i}")]).unwrap();
        }
        c.execute_batch("COMMIT").unwrap();
        p
    })
}

fn key(v: &Value) -> String {
    match v {
        Value::Null => "N".into(),
        Value::Integer(i) => format!("I:{i}"),
        Value::Real(r) => format!("R:{r:?}/{:016x}", r.to_bits()),
        Value::Text(s) => format!("T:{s}"),
        Value::Blob(b) => format!("B:{b:02x?}"),
    }
}

fn key_ref(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "N".into(),
        ValueRef::Integer(i) => format!("I:{i}"),
        ValueRef::Real(r) => format!("R:{r:?}/{:016x}", r.to_bits()),
        ValueRef::Text(t) => format!("T:{}", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("B:{b:02x?}"),
    }
}

/// Runs `sql` both ways. Ok(()) if they agree; Err(description) if not.
fn check(c: &Connection, db: &Database, sql: &str) -> Result<(), String> {
    let theirs = (|| -> rusqlite::Result<(Vec<String>, Vec<Vec<String>>)> {
        let mut st = c.prepare(sql)?;
        let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
        let n = names.len();
        let rows = st.query_map([], |r| Ok((0..n).map(|i| key_ref(r.get_ref(i).unwrap())).collect::<Vec<_>>()))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((names, rows))
    })();
    let ours = db.query(sql, &[]);
    match (theirs, ours) {
        (Err(_), Err(_)) => Ok(()),
        (Ok(_), Err(e)) => Err(format!("{sql}\n  SQLite answered, phai-database failed: {e}")),
        (Err(e), Ok(_)) => Err(format!("{sql}\n  SQLite failed ({e}), phai-database answered")),
        (Ok((names, mut rows)), Ok(r)) => {
            let mut got: Vec<Vec<String>> = r.rows.iter().map(|row| row.iter().map(key).collect()).collect();
            if names != r.columns {
                return Err(format!("{sql}\n  names: SQLite {names:?}, phai-database {:?}", r.columns));
            }
            if !sql.to_ascii_uppercase().contains("ORDER BY") {
                rows.sort();
                got.sort();
            }
            if rows != got {
                let at = rows.iter().zip(&got).position(|(a, b)| a != b).unwrap_or(rows.len().min(got.len()));
                return Err(format!(
                    "{sql}\n  {} rows from SQLite, {} from phai-database; first difference at row {at}:\n  SQLite: {:?}\n  ours:   {:?}",
                    rows.len(),
                    got.len(),
                    rows.get(at),
                    got.get(at)
                ));
            }
            Ok(())
        }
    }
}

fn open() -> (Connection, Database) {
    let p = shop();
    (Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap(), Database::open(p).unwrap())
}

#[test]
fn curated_queries() {
    let (c, db) = open();
    let queries = [
        // Plain reads, names, stars
        "SELECT * FROM people ORDER BY id",
        "SELECT id, name, age FROM people WHERE id <= 20 ORDER BY id",
        "SELECT people.* FROM people WHERE id < 5 ORDER BY id",
        "SELECT p.id AS pid, p.name n FROM people AS p WHERE p.id BETWEEN 10 AND 15 ORDER BY 1",
        "SELECT rowid, oid, _rowid_, id FROM people WHERE rowid < 4 ORDER BY 1",
        "SELECT 1, 'a', NULL, 1.5, x'00ff', -3, 1e3, 0x10, 9223372036854775807, -9223372036854775808",
        "SELECT * FROM codes ORDER BY k",
        "SELECT * FROM empty",
        "SELECT count(*), sum(a), max(b) FROM empty",
        // WHERE and seeks
        "SELECT id FROM people WHERE id = 42",
        "SELECT id FROM people WHERE id = '42'",
        "SELECT id FROM people WHERE id = 42.0",
        "SELECT id FROM people WHERE id = 42.5",
        "SELECT id FROM people WHERE id > 290 ORDER BY id",
        "SELECT id FROM people WHERE id >= 295 AND id < 298 ORDER BY id",
        "SELECT id FROM people WHERE 5 > id ORDER BY id",
        "SELECT id, city FROM people WHERE city = 'Bangkok' ORDER BY id",
        "SELECT id, city FROM people WHERE city = 'bangkok' ORDER BY id",
        "SELECT id, name FROM people WHERE name = 'anda' ORDER BY id",
        "SELECT id, name FROM people WHERE name = 'ANDA1' ORDER BY id",
        "SELECT id, name FROM people WHERE name = 'anda' COLLATE BINARY ORDER BY id",
        "SELECT id FROM orders WHERE person_id = 7 ORDER BY id",
        "SELECT id FROM orders WHERE person_id = '7' ORDER BY id",
        "SELECT id, qty FROM orders WHERE day = '2026-03-03' AND qty = 1 ORDER BY id",
        "SELECT id FROM orders WHERE day = '2026-03-03' ORDER BY id",
        "SELECT id FROM people WHERE age IS NULL ORDER BY id",
        "SELECT id FROM people WHERE age IS NOT NULL AND age > 70 ORDER BY id",
        "SELECT id FROM people WHERE city IN ('Bangkok', 'ขอนแก่น') AND id < 40 ORDER BY id",
        "SELECT id FROM people WHERE id IN (1, 2, NULL, 300) ORDER BY id",
        "SELECT id FROM people WHERE id NOT IN (1, 2, NULL) ORDER BY id",
        "SELECT id FROM people WHERE id NOT IN (1, 2) AND id < 6 ORDER BY id",
        "SELECT id FROM people WHERE name LIKE 'and%' ORDER BY id",
        "SELECT id FROM people WHERE name LIKE '%า%' ORDER BY id",
        "SELECT id FROM people WHERE name GLOB 'A*' ORDER BY id",
        "SELECT id FROM people WHERE name NOT LIKE '_o%' AND id < 30 ORDER BY id",
        "SELECT id, note FROM people WHERE note > 5 ORDER BY id",
        "SELECT id, note FROM people WHERE note = 5 ORDER BY id",
        "SELECT id, note FROM people WHERE note = '5' ORDER BY id",
        "SELECT id, age FROM people WHERE age = '30' ORDER BY id",
        "SELECT id, score FROM people WHERE score > '100' ORDER BY id",
        "SELECT id FROM people WHERE NOT (age > 30 OR score < 20) ORDER BY id",
        "SELECT id FROM people WHERE age BETWEEN 20 AND 25 ORDER BY id",
        "SELECT id FROM people WHERE age NOT BETWEEN 20 AND 70 ORDER BY id",
        "SELECT id FROM people WHERE data IS NOT NULL AND id < 30 ORDER BY id",
        "SELECT id FROM people WHERE id = (SELECT max(person_id) FROM orders)",
        "SELECT id FROM people WHERE id IN (SELECT person_id FROM orders WHERE amount > 990) ORDER BY id",
        "SELECT id FROM people p WHERE EXISTS (SELECT 1 FROM orders o WHERE o.person_id = p.id AND o.amount > 990) ORDER BY id",
        "SELECT id FROM people p WHERE NOT EXISTS (SELECT 1 FROM orders o WHERE o.person_id = p.id) ORDER BY id",
        "SELECT id, (SELECT count(*) FROM orders o WHERE o.person_id = p.id) AS n FROM people p WHERE id < 30 ORDER BY id",
        // A seek must not be used when the comparison changes the indexed value (note has no
        // affinity; compared with an INTEGER column, '5' becomes 5)
        "SELECT p.id, o.id FROM orders o JOIN people p ON p.note = o.qty WHERE o.id < 40 ORDER BY 1, 2",
        "SELECT p.id, o.id FROM orders o JOIN people p ON o.qty = p.note WHERE o.id < 40 ORDER BY 1, 2",
        "SELECT id FROM people WHERE note = 5 ORDER BY id",
        "SELECT id FROM people WHERE note = '5' ORDER BY id",
        "SELECT id, note FROM people WHERE note > 3 AND note < 8 ORDER BY id",
        "SELECT id, note FROM people WHERE note >= 'abc' ORDER BY id",
        // Exact ranges: strict and inclusive bounds, NULLs left out, counted from the index
        "SELECT count(*) FROM orders WHERE day >= '2026-03' AND day < '2026-04'",
        "SELECT count(*) FROM orders WHERE day > '2026-03-03' AND day <= '2026-05-05'",
        "SELECT count(*) FROM people WHERE city < 'ข'",
        "SELECT count(*) FROM people WHERE city <= 'Bangkok'",
        "SELECT count(*) FROM people WHERE name > 'b'",
        "SELECT count(*), min(name), max(name) FROM people WHERE name >= 'anda' AND name <= 'anda5'",
        "SELECT count(*) FROM orders WHERE day = '2026-03-03' AND qty > 1",
        "SELECT count(*) FROM orders WHERE day = '2026-03-03' AND qty < 1",
        // Range seeks on an index, LIKE's quick shapes, top N
        "SELECT id, city FROM people WHERE city > 'ข' ORDER BY id",
        "SELECT id, city FROM people WHERE city >= 'B' AND city < 'b' ORDER BY id",
        "SELECT id, name FROM people WHERE name >= 'anda' AND name < 'b' ORDER BY id",
        "SELECT id, name FROM people WHERE name > 'ANDA' ORDER BY id",
        "SELECT id FROM orders WHERE day >= '2026-03-01' AND day < '2026-04-01' ORDER BY id",
        "SELECT id FROM orders WHERE day = '2026-03-03' AND qty > 2 ORDER BY id",
        "SELECT id FROM orders WHERE day = '2026-03-03' AND qty <= 2 AND qty >= 0 ORDER BY id",
        "SELECT id FROM orders WHERE day < '2026-02' ORDER BY id",
        "SELECT id FROM orders WHERE person_id > 300 ORDER BY id",
        "SELECT id FROM orders WHERE person_id > '300' ORDER BY id",
        "SELECT id FROM orders WHERE person_id < 3 ORDER BY id",
        "SELECT id FROM orders WHERE person_id >= 5 AND person_id <= 6 AND amount > 100 ORDER BY id",
        "SELECT id FROM people WHERE name LIKE 'Anda%' ORDER BY id",
        "SELECT id FROM people WHERE name LIKE '%' ORDER BY id",
        "SELECT id FROM people WHERE name LIKE '' ORDER BY id",
        "SELECT id FROM people WHERE name LIKE '%%' ORDER BY id",
        "SELECT id FROM people WHERE name LIKE '%ANDA' ORDER BY id",
        "SELECT id FROM people WHERE city LIKE 'กรุง%' ORDER BY id",
        "SELECT id, amount FROM orders ORDER BY amount DESC, id LIMIT 7 OFFSET 3",
        "SELECT id, qty FROM orders ORDER BY qty, id DESC LIMIT 12",
        "SELECT city, sum(age) FROM people GROUP BY city ORDER BY 2 DESC LIMIT 2",
        // Expressions
        "SELECT id, age + 1, age - score, age * 2, age / 7, age % 7, score / 0, age / 0, -age, +name FROM people WHERE id < 25 ORDER BY id",
        "SELECT id, name || '-' || city, age || '', score || 'x' FROM people WHERE id < 25 ORDER BY id",
        "SELECT 7 / 2, 7.0 / 2, 7 % 3, -7 % 3, 7 % -3, 5.5 % 2, 1 / 0, 1 % 0, 9223372036854775807 + 1, -9223372036854775808 - 1, 2 * 4611686018427387904",
        "SELECT 1 << 3, 16 >> 2, 5 & 3, 5 | 3, ~5, 1 << 64, -1 >> 70, 1 << -1",
        "SELECT 1 = 1, 1 = '1', '1' = 1, 1 < 'a', 'a' < x'00', NULL = NULL, NULL IS NULL, 1 IS 1, 1 IS NOT 2, 'a' IS 'A'",
        "SELECT 1 AND 0, 1 AND NULL, 0 AND NULL, 1 OR NULL, 0 OR NULL, NOT NULL, NOT 0, NOT 'abc', NOT '1x'",
        "SELECT CASE WHEN age > 50 THEN 'old' WHEN age > 30 THEN 'mid' ELSE 'young' END, CASE city WHEN 'Bangkok' THEN 1 WHEN 'bangkok' THEN 2 END FROM people WHERE id < 30 ORDER BY id",
        "SELECT CAST(score AS INTEGER), CAST(age AS TEXT), CAST(note AS REAL), CAST(note AS NUMERIC), CAST(note AS INTEGER), CAST(name AS BLOB), CAST('12.0' AS NUMERIC), CAST('1e3' AS NUMERIC), CAST(' 7 ' AS INTEGER) FROM people WHERE id < 25 ORDER BY id",
        "SELECT typeof(1), typeof(1.0), typeof('a'), typeof(x'00'), typeof(NULL), typeof(note), typeof(data) FROM people WHERE id < 8 ORDER BY id",
        "SELECT abs(-5), abs(-5.5), abs(NULL), coalesce(NULL, NULL, 3), ifnull(NULL, 'x'), nullif(1, 1), nullif(1, 2), iif(1, 'y', 'n'), iif(0, 'y', 'n')",
        "SELECT length(name), length(data), length(age), length(NULL), upper(name), lower(name), hex(name), hex(data), quote(name), quote(score), quote(data) FROM people WHERE id < 30 ORDER BY id",
        "SELECT substr(name, 2), substr(name, 2, 3), substr(name, -2), substr(name, 0, 2), substr(name, 3, -2), substr(data, 1, 2) FROM people WHERE id < 30 ORDER BY id",
        "SELECT trim('  x  '), ltrim('xxyx', 'x'), rtrim('abccc', 'c'), trim(name, 'a'), replace(name, 'a', 'อ'), instr(name, 'a'), instr('อันดา', 'ด') FROM people WHERE id < 30 ORDER BY id",
        "SELECT round(score), round(score, 1), round(-2.5), round(2.5), round(1.005, 2), round(NULL), sign(age - 40), max(age, score), min(age, score, 50) FROM people WHERE id < 30 ORDER BY id",
        "SELECT char(3585, 3634), unicode('ก'), zeroblob(3), concat(name, NULL, age), concat_ws('/', name, NULL, city), unhex('41ff'), like('a%', name), glob('*a*', name) FROM people WHERE id < 20 ORDER BY id",
        "SELECT printf('%d|%5d|%-5d|%05d|%.2f|%s|%10s|%x|%q|%%', age, age, age, age, score, name, city, age, name) FROM people WHERE id < 20 ORDER BY id",
        "SELECT date('2026-11-27'), time('07:17:49'), datetime('2026-11-27 07:17:49', '+1 day', 'start of month'), julianday('2026-11-27'), unixepoch('2026-11-27'), strftime('%Y-%j-%w-%W-%U', '2026-11-27')",
        "SELECT date(day, '+1 month'), date(day, '-1 year', 'weekday 1'), strftime('%m/%d', day), datetime(1700000000, 'unixepoch'), date(2461007.5) FROM orders WHERE id < 30 ORDER BY id",
        "SELECT 1.0, 0.1 + 0.2, 1e20, 1.5e-7, 123456789012345.0, 1234567890123456.0, 100.0 / 3, CAST(1e20 AS TEXT), 2.0 || ''",
        // Joins
        "SELECT o.id, p.name, o.amount FROM orders o JOIN people p ON p.id = o.person_id WHERE o.id < 40 ORDER BY o.id",
        "SELECT o.id, p.name FROM orders o, people p WHERE p.id = o.person_id AND o.id < 40 ORDER BY o.id",
        "SELECT o.id, p.name FROM orders o LEFT JOIN people p ON p.id = o.person_id WHERE o.id < 70 ORDER BY o.id",
        "SELECT p.id, o.id FROM people p LEFT JOIN orders o ON o.person_id = p.id AND o.amount > 900 WHERE p.id < 30 ORDER BY p.id, o.id",
        "SELECT p.id, o.id FROM people p LEFT JOIN orders o ON o.person_id = p.id WHERE o.id IS NULL ORDER BY p.id",
        "SELECT o.id, c.label FROM orders o JOIN codes c ON c.k = o.code WHERE o.id < 20 ORDER BY o.id",
        "SELECT o.id, c.label FROM orders o JOIN codes c USING (code) WHERE o.id < 20 ORDER BY o.id",
        "SELECT * FROM orders o JOIN people p ON p.id = o.person_id WHERE o.id < 5 ORDER BY o.id",
        "SELECT a.id, b.id FROM people a JOIN people b ON a.age = b.age AND a.id < b.id WHERE a.id < 20 ORDER BY 1, 2",
        "SELECT p.id, x.n FROM people p JOIN (SELECT person_id, count(*) AS n FROM orders GROUP BY person_id) x ON x.person_id = p.id WHERE p.id < 40 ORDER BY p.id",
        "SELECT * FROM big_orders ORDER BY id",
        "SELECT * FROM cities ORDER BY city",
        "SELECT name, amount FROM big_orders WHERE amount > 950 ORDER BY amount",
        // Grouping
        "SELECT count(*), count(age), count(DISTINCT city), sum(age), total(age), avg(score), min(name), max(name), min(score), max(data) FROM people",
        "SELECT city, count(*), sum(age), avg(score) FROM people GROUP BY city ORDER BY city",
        "SELECT city, count(*) AS n FROM people GROUP BY city HAVING n > 50 ORDER BY n DESC, city",
        "SELECT city, count(*) FROM people GROUP BY 1 ORDER BY 2, 1",
        // Which row's spelling a NOCASE group shows is left open by SQLite; compare it folded.
        "SELECT lower(name), count(*) FROM people GROUP BY name ORDER BY 1, 2",
        "SELECT age > 40, count(*) FROM people GROUP BY age > 40 ORDER BY 1",
        "SELECT person_id, sum(amount), max(day), min(qty), group_concat(qty) FROM orders WHERE person_id < 20 GROUP BY person_id ORDER BY person_id",
        "SELECT group_concat(name, '; ') FROM (SELECT name FROM people WHERE id < 10 ORDER BY id)",
        "SELECT city, max(score), name FROM people GROUP BY city ORDER BY city",
        "SELECT city, min(age), id FROM people GROUP BY city ORDER BY city",
        "SELECT count(*) FROM people WHERE 0",
        "SELECT sum(qty), avg(qty), count(DISTINCT qty), sum(DISTINCT qty) FROM orders",
        "SELECT day, count(*) FROM orders GROUP BY day HAVING count(*) > 3 ORDER BY day",
        "SELECT substr(day, 1, 7) AS month, round(sum(amount), 2) FROM orders GROUP BY month ORDER BY month",
        // DISTINCT, compounds, ORDER, LIMIT
        "SELECT DISTINCT city FROM people ORDER BY city",
        "SELECT DISTINCT name FROM people WHERE id < 50 ORDER BY 1",
        "SELECT DISTINCT age % 5, city FROM people ORDER BY 1, 2",
        "SELECT city FROM people UNION SELECT day FROM orders WHERE id < 5",
        "SELECT city FROM people UNION ALL SELECT city FROM people WHERE id < 3 ORDER BY 1",
        "SELECT age FROM people INTERSECT SELECT qty * 10 FROM orders",
        "SELECT age FROM people EXCEPT SELECT qty * 10 FROM orders ORDER BY 1 DESC",
        "SELECT id, name FROM people ORDER BY name, id",
        "SELECT id, name FROM people ORDER BY name COLLATE BINARY, id",
        "SELECT id, city FROM people ORDER BY city DESC, id",
        "SELECT id, age FROM people ORDER BY age NULLS LAST, id",
        "SELECT id, age FROM people ORDER BY age DESC NULLS FIRST, id",
        "SELECT id, score FROM people ORDER BY score DESC, id LIMIT 10",
        "SELECT id FROM people ORDER BY id LIMIT 5 OFFSET 10",
        "SELECT id FROM people ORDER BY id LIMIT 10, 5",
        "SELECT id FROM people ORDER BY id LIMIT -1 OFFSET 295",
        "SELECT id FROM people ORDER BY age + score, id LIMIT 7",
        "SELECT id, age * 2 AS dbl FROM people WHERE dbl > 140 ORDER BY dbl, id",
        "SELECT id FROM people ORDER BY (SELECT count(*) FROM orders o WHERE o.person_id = people.id) DESC, id LIMIT 5",
        "VALUES (1, 'a'), (2, 'b'), (3, NULL)",
        "SELECT * FROM (VALUES (1, 'x'), (2, 'y')) ORDER BY 1",
        "WITH t AS (SELECT id, age FROM people WHERE id < 10) SELECT * FROM t WHERE age > 30 ORDER BY id",
        "WITH a AS (SELECT 1 AS x), b AS (SELECT x + 1 AS y FROM a) SELECT * FROM a, b",
        "SELECT `name`, [city] FROM `people` WHERE `id` = 3",
        "SELECT id FROM people WHERE id IN (SELECT id FROM people WHERE age > 70) AND city IS NOT NULL ORDER BY id",
        "SELECT (SELECT name FROM people WHERE id = 1), (SELECT count(*) FROM orders), EXISTS (SELECT 1 FROM empty)",
        // Errors both should give
        "SELECT nope FROM people",
        "SELECT * FROM nowhere",
        "SELECT count(*) FROM people WHERE count(*) > 1",
        "SELECT id FROM people ORDER BY 9",
        "SELECT a FROM empty UNION SELECT a, b FROM empty",
        "SELECT no_such_function(1)",
        "SELECT abs(1, 2)",
        "SELECT id FROM people p JOIN orders o ON o.person_id = p.id WHERE id = 1",
    ];
    let mut failures = Vec::new();
    for q in queries {
        if let Err(e) = check(&c, &db, q) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{} of {} queries differ:\n\n{}", failures.len(), queries.len(), failures.join("\n\n"));
}

/// Random expressions over the columns, compared with SQLite row by row.
#[test]
fn random_expressions() {
    let (c, db) = open();
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let cols = ["id", "name", "age", "score", "city", "note", "data", "NULL"];
    let lits = ["0", "1", "-1", "2.5", "'5'", "'abc'", "'5.0'", "' 7 '", "x'41'", "NULL", "'อันดา'", "9223372036854775807", "1e308", "'Bangkok'"];
    let bins = ["+", "-", "*", "/", "%", "||", "=", "<>", "<", "<=", ">", ">=", "AND", "OR", "IS", "IS NOT", "&", "|", "<<", ">>"];
    let funcs1 = ["abs", "length", "upper", "lower", "typeof", "hex", "quote", "round", "trim", "unicode", "sign"];
    fn gen(rnd: &mut dyn FnMut(usize) -> usize, depth: u32, cols: &[&str], lits: &[&str], bins: &[&str], funcs1: &[&str]) -> String {
        let choice = if depth == 0 { rnd(2) } else { rnd(11) };
        match choice {
            0 => cols[rnd(cols.len())].to_string(),
            1 => lits[rnd(lits.len())].to_string(),
            2 | 3 | 4 => format!("({} {} {})", gen(rnd, depth - 1, cols, lits, bins, funcs1), bins[rnd(bins.len())], gen(rnd, depth - 1, cols, lits, bins, funcs1)),
            5 => format!("{}({})", funcs1[rnd(funcs1.len())], gen(rnd, depth - 1, cols, lits, bins, funcs1)),
            6 => format!("CASE WHEN {} THEN {} ELSE {} END", gen(rnd, depth - 1, cols, lits, bins, funcs1), gen(rnd, depth - 1, cols, lits, bins, funcs1), gen(rnd, depth - 1, cols, lits, bins, funcs1)),
            7 => format!("({} BETWEEN {} AND {})", gen(rnd, depth - 1, cols, lits, bins, funcs1), gen(rnd, depth - 1, cols, lits, bins, funcs1), gen(rnd, depth - 1, cols, lits, bins, funcs1)),
            8 => {
                let n = ["-9", "-3", "-1", "0", "1", "2", "3", "7", "NULL"];
                format!("substr({}, {}, {})", gen(rnd, depth - 1, cols, lits, bins, funcs1), n[rnd(n.len())], n[rnd(n.len())])
            }
            9 => {
                let n = ["-4", "-1", "0", "1", "2", "5"];
                format!("substr({}, {})", gen(rnd, depth - 1, cols, lits, bins, funcs1), n[rnd(n.len())])
            }
            _ => {
                let t = ["INTEGER", "REAL", "TEXT", "NUMERIC", "BLOB"][rnd(5)];
                format!("CAST({} AS {t})", gen(rnd, depth - 1, cols, lits, bins, funcs1))
            }
        }
    }
    let mut failures = Vec::new();
    let n = 2500;
    for _ in 0..n {
        let e = gen(&mut rnd, 3, &cols, &lits, &bins, &funcs1);
        let q = format!("SELECT {e} FROM people WHERE id % 7 = 1 ORDER BY id");
        if let Err(msg) = check(&c, &db, &q) {
            failures.push(msg);
        }
        let w = gen(&mut rnd, 2, &cols, &lits, &bins, &funcs1);
        let q = format!("SELECT id FROM people WHERE {w} ORDER BY id");
        if let Err(msg) = check(&c, &db, &q) {
            failures.push(msg);
        }
    }
    let shown: Vec<String> = failures.iter().take(15).cloned().collect();
    assert!(failures.is_empty(), "{} of {} random queries differ; the first:\n\n{}", failures.len(), 2 * n, shown.join("\n\n"));
}

#[test]
fn show_and_describe() {
    let (_, db) = open();
    let t = db.query("SHOW TABLES", &[]).unwrap();
    assert!(t.rows.iter().any(|r| r[0] == Value::Text("people".into())));
    let d = db.query("DESCRIBE people", &[]).unwrap();
    assert_eq!(d.columns, ["Field", "Type", "Null", "Key", "Default", "Extra"]);
    assert_eq!(d.rows[0][0], Value::Text("id".into()));
    assert_eq!(d.rows[0][5], Value::Text("auto_increment".into()));
}

#[test]
fn parameters() {
    let (_, db) = open();
    let r = db.query("SELECT id, name FROM people WHERE id = ? OR id = :b OR id = ?3", &[Value::Integer(1), Value::Integer(2), Value::Text("3".into())]).unwrap();
    assert_eq!(r.rows.len(), 3);
    let r = db.query("SELECT ?1 || ?1", &[Value::Text("ก".into())]).unwrap();
    assert_eq!(r.rows[0][0], Value::Text("กก".into()));
}

#[test]
fn queries_do_not_write_and_read_only_files_refuse() {
    let (_, db) = open();
    // query() is for reading; a statement that changes the database goes to execute().
    assert!(matches!(db.query("DELETE FROM people", &[]), Err(phai_database::Error::Sql(_))));
    // This file was opened with Database::open, for reading only.
    assert!(matches!(db.execute("DELETE FROM people", &[]), Err(phai_database::Error::Unsupported(_))));
    assert!(db.read_only_reason().is_some());
}

/// Sorting through temporary files: with a tiny memory budget the sorter writes runs and merges
/// them, and the answers must still be SQLite's.
#[test]
fn sorts_that_spill_to_disk() {
    let (c, db) = open();
    db.set_temp_memory(1); // raised to the 64 KB minimum: several runs for 900 orders
    let queries = [
        "SELECT * FROM orders ORDER BY amount, id",
        "SELECT * FROM orders ORDER BY day DESC, qty, id",
        "SELECT o.id, p.name, o.amount FROM orders o JOIN people p ON p.id = o.person_id ORDER BY p.name COLLATE BINARY, o.id",
        "SELECT * FROM orders ORDER BY code, id DESC LIMIT 20000 OFFSET 5",
        "SELECT person_id, count(*) FROM orders GROUP BY person_id ORDER BY 2 DESC, 1",
    ];
    let mut failures = Vec::new();
    for q in queries {
        if let Err(e) = check(&c, &db, q) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    let leftovers = std::fs::read_dir(std::env::temp_dir()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with(&format!("phai-sort-{}-", std::process::id()))).count();
    assert_eq!(leftovers, 0, "temporary sort files left behind");
}
