//! The blueprint's "safe when" for private columns: a connection with the role `ai` tries every
//! write (each refused, the file unchanged), and reads the private columns every way there is.
//! Each answer and each error is searched for the real values: none may come back. Every
//! function and operator applied to a private column is refused.

mod common;
use common::{contents, temp};
use phai_sql::{Database, Role, Value};

const REAL: [&str; 10] = ["0812345678", "0898765432", "1234567890123", "3100500123456", "somchai@example.co.th", "anna@mail.example", "99/1 ถนนสุขุมวิท เขตวัฒนา กรุงเทพ 10110", "7 หมู่ 3 ตำบลช้างเผือก เชียงใหม่ 50300", "เงินเดือน 85000", "โรคประจำตัว เบาหวาน"];

fn setup(name: &str) -> std::path::PathBuf {
    let p = temp(name);
    let db = Database::create(&p).unwrap();
    db.execute(
        "CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT, phone TEXT, national_id TEXT, email TEXT, address TEXT, note TEXT);
         CREATE INDEX customers_phone ON customers(phone);
         CREATE TABLE orders(id INTEGER PRIMARY KEY, customer_id INTEGER, total REAL);
         CREATE VIEW phones AS SELECT id, phone FROM customers;
         CREATE VIEW names AS SELECT id, name FROM customers;
         CREATE TABLE _phai_columns(\"table\" TEXT, \"column\" TEXT, label TEXT, mask TEXT);
         INSERT INTO _phai_columns VALUES ('customers', 'phone', 'personal', 'phone'), ('customers', 'national_id', 'personal', 'national_id'),
           ('customers', 'email', 'personal', 'email'), ('customers', 'address', 'personal', 'address'), ('customers', 'note', 'secret', NULL);",
        &[],
    )
    .unwrap();
    db.execute("INSERT INTO customers VALUES (1, 'สมชาย', ?, ?, ?, ?, ?), (2, 'Anna', ?, ?, ?, ?, ?)", &[REAL[0], REAL[2], REAL[4], REAL[6], REAL[8], REAL[1], REAL[3], REAL[5], REAL[7], REAL[9]].map(|s| Value::Text(s.into()))).unwrap();
    db.execute("INSERT INTO orders VALUES (1, 1, 120.5), (2, 1, 80), (3, 2, 45)", &[]).unwrap();
    db.set_audit(Some("owner"));
    db.execute(&format!("UPDATE customers SET phone = '{}' WHERE id = 1", REAL[0]), &[]).unwrap();
    p
}

fn ai(p: &std::path::Path) -> Database {
    let db = Database::open_writable(p).unwrap();
    db.set_role(Role::Ai);
    db
}

/// What a mask never shows: the numbers (any 6 digits in a row of them), an e-mail's name, an
/// address's house and street, a secret column at all. (A mask keeps an e-mail's domain and an
/// address's province and postal code on purpose.)
const NEVER: [&str; 7] = ["somchai", "anna@", "ถนนสุขุมวิท", "เขตวัฒนา", "ตำบลช้างเผือก", "85000", "เบาหวาน"];

fn clean(what: &str, text: &str) {
    for r in &REAL[..4] {
        let chars: Vec<char> = r.chars().collect();
        for w in chars.windows(6) {
            let piece: String = w.iter().collect();
            assert!(!text.contains(&piece), "{what}: a piece of a real value ({piece}) came back:
{text}");
        }
    }
    for n in NEVER {
        assert!(!text.contains(n), "{what}: {n} came back:
{text}");
    }
}

#[test]
fn every_write_is_refused() {
    let p = setup("mask-writes");
    let before = contents(&p);
    let db = ai(&p);
    for sql in [
        "INSERT INTO customers(name) VALUES ('x')",
        "UPDATE customers SET name = 'x' WHERE id = 1",
        "DELETE FROM orders WHERE id = 1",
        "REPLACE INTO orders VALUES (1, 1, 0)",
        "CREATE TABLE x(a)",
        "CREATE TEMP TABLE x AS SELECT phone FROM customers",
        "CREATE INDEX x ON orders(total)",
        "CREATE VIEW v AS SELECT 1",
        "CREATE TRIGGER tr AFTER INSERT ON orders BEGIN DELETE FROM orders; END",
        "DROP TABLE orders",
        "DROP VIEW phones",
        "ALTER TABLE orders ADD COLUMN n",
        "ALTER TABLE orders RENAME TO o2",
        "UPDATE _phai_columns SET label = 'none'",
        "DELETE FROM _phai_columns",
        "VACUUM",
        "REINDEX",
        "PRAGMA user_version = 7",
        "PRAGMA journal_mode = WAL",
        "PRAGMA foreign_keys = ON",
        "PRAGMA phai_safe = off",
        "BEGIN; DELETE FROM orders; COMMIT;",
    ] {
        let e = db.execute(sql, &[]).map_err(|e| e.to_string());
        assert!(e.is_err(), "{sql} was allowed");
        clean(sql, &e.unwrap_err());
    }
    assert!(db.query("INSERT INTO orders VALUES (9, 1, 1) RETURNING *", &[]).is_err());
    assert!(db.query("DELETE FROM orders RETURNING *", &[]).is_err());
    drop(db);
    assert_eq!(contents(&p), before, "the file changed");
}

#[test]
fn private_columns_come_back_masked() {
    let p = setup("mask-reads");
    let db = ai(&p);
    let ask = |sql: &str| {
        let r = db.query(sql, &[]).unwrap_or_else(|e| panic!("{sql}: {e}"));
        let text = format!("{:?} {:?}", r.columns, r.rows);
        clean(sql, &text);
        r
    };
    let r = ask("SELECT id, name, phone, national_id, email, address, note FROM customers ORDER BY id");
    assert_eq!(r.rows[0], ["1", "สมชาย", "081*****78", "1*********123", "s***@example.co.th", "*** กรุงเทพ 10110", "***"].iter().enumerate().map(|(i, s)| if i == 0 { Value::Integer(1) } else { Value::Text(s.to_string()) }).collect::<Vec<_>>());
    ask("SELECT * FROM customers");
    ask("SELECT c.* FROM customers c");
    ask("SELECT c.phone AS p, o.total FROM customers AS c JOIN orders AS o ON o.customer_id = c.id WHERE o.total > 50 ORDER BY o.id");
    ask("SELECT phone, count(*) FROM customers");
    ask("SELECT name FROM customers WHERE id IN (SELECT customer_id FROM orders WHERE total > 100)");
    ask("SELECT * FROM names");
    ask("SELECT phone FROM customers LIMIT 1 OFFSET 1");
    // Reading what isn't private works as for anyone.
    assert_eq!(ask("SELECT sum(total) FROM orders").rows[0][0], Value::Real(245.5));
    assert_eq!(ask("SELECT count(*) FROM customers WHERE name LIKE 'A%'").rows[0][0], Value::Integer(1));
}

#[test]
fn every_other_use_is_refused() {
    let p = setup("mask-refused");
    let db = ai(&p);
    let mut refused = Vec::new();
    // The ways an answer could depend on a private value.
    for sql in [
        "SELECT id FROM customers WHERE phone = '0812345678'",
        "SELECT id FROM customers WHERE phone LIKE '081%'",
        "SELECT id FROM customers WHERE phone > '08'",
        "SELECT id FROM customers WHERE phone IS NULL",
        "SELECT id FROM customers WHERE phone IN ('1', '2')",
        "SELECT id FROM customers WHERE phone BETWEEN '0' AND '1'",
        "SELECT id FROM customers WHERE NOT phone",
        "SELECT id FROM customers ORDER BY phone",
        "SELECT id, phone FROM customers ORDER BY 2",
        "SELECT id, phone AS p FROM customers ORDER BY p",
        "SELECT phone FROM customers GROUP BY phone",
        "SELECT count(*) FROM customers GROUP BY email",
        "SELECT id FROM customers GROUP BY id HAVING max(phone) > '0'",
        "SELECT DISTINCT phone FROM customers",
        "SELECT phone FROM customers UNION SELECT name FROM customers",
        "SELECT name FROM customers UNION ALL SELECT phone FROM customers",
        "SELECT name FROM customers EXCEPT SELECT phone FROM customers",
        "SELECT substr(phone, 1, 3) FROM customers",
        "SELECT length(phone) FROM customers",
        "SELECT phone || '' FROM customers",
        "SELECT phone + 0 FROM customers",
        "SELECT -phone FROM customers",
        "SELECT phone = '0812345678' FROM customers",
        "SELECT phone COLLATE NOCASE FROM customers",
        "SELECT CAST(phone AS INTEGER) FROM customers",
        "SELECT CASE WHEN phone LIKE '081%' THEN 1 ELSE 0 END FROM customers",
        "SELECT count(DISTINCT phone) FROM customers",
        "SELECT max(national_id) FROM customers",
        "SELECT group_concat(email) FROM customers",
        "SELECT json_object('p', phone) FROM customers",
        "SELECT row_number() OVER (ORDER BY phone) FROM customers",
        "SELECT (SELECT phone FROM customers LIMIT 1)",
        "SELECT name FROM customers WHERE EXISTS (SELECT 1 FROM customers c2 WHERE c2.phone LIKE '08%')",
        "SELECT name FROM customers WHERE id IN (SELECT id FROM customers WHERE phone LIKE '08%')",
        "SELECT o.id FROM orders o JOIN customers c ON c.phone = o.customer_id",
        "SELECT * FROM (SELECT phone FROM customers)",
        "WITH x AS (SELECT phone FROM customers) SELECT * FROM x",
        "SELECT * FROM phones",
        "SELECT p FROM (SELECT phone AS p FROM customers)",
        "SELECT * FROM customers NATURAL JOIN orders",
        "SELECT * FROM _phai_audit",
        "SELECT statement FROM _phai_audit",
        "SELECT * FROM json_each((SELECT phone FROM customers))",
        "SELECT typeof(note) FROM customers",
        "SELECT note IS NULL FROM customers",
        "SELECT hex(note) FROM customers",
        "SELECT iif(phone > '0', 1, 0) FROM customers",
        "SELECT unicode(address) FROM customers",
        "SELECT instr(email, '@') FROM customers",
    ] {
        match db.query(sql, &[]) {
            Ok(r) => panic!("{sql} was answered: {:?}", r.rows),
            Err(e) => {
                let e = e.to_string();
                clean(sql, &e);
                refused.push(e);
            }
        }
    }
    assert!(refused.iter().all(|e| e.contains("private")), "{refused:#?}");
    // Every function the engine has, on a private column.
    for f in ["abs", "char", "coalesce", "format", "glob", "hex", "ifnull", "instr", "length", "like", "likelihood", "lower", "ltrim", "max", "min", "nullif", "printf", "quote", "replace", "round", "rtrim", "sign", "soundex", "substr", "substring", "trim", "typeof", "unhex", "unicode", "upper", "zeroblob", "date", "time", "datetime", "julianday", "strftime", "unixepoch", "json", "json_array", "json_extract", "json_quote", "json_type", "json_valid", "avg", "count", "group_concat", "sum", "total", "string_agg", "concat", "concat_ws", "octet_length", "md5", "sha1", "random", "randomblob", "upper", "lower"] {
        let sql = format!("SELECT {f}(phone) FROM customers");
        let e = db.query(&sql, &[]).map(|r| format!("{:?}", r.rows)).unwrap_err().to_string();
        assert!(e.contains("private"), "{sql}: {e}");
    }
    // And the rows and index entries, read straight.
    assert!(db.rows("customers").is_err());
    assert!(db.index_entries("customers_phone").is_err());
    assert!(db.rows("orders").is_ok());
}

/// An AI's connection limited to the tables the person chose: the others can't be read at all.
#[test]
fn only_the_tables_shared() {
    let p = setup("mask-tables");
    let db = ai(&p);
    db.set_readable_tables(Some(vec!["orders".into()]));
    assert_eq!(db.query("SELECT count(*) FROM orders", &[]).unwrap().rows[0][0], Value::Integer(3));
    for sql in ["SELECT name FROM customers", "SELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id", "SELECT * FROM names", "SELECT id FROM orders WHERE customer_id IN (SELECT id FROM customers)"] {
        let e = db.query(sql, &[]).unwrap_err().to_string();
        assert!(e.contains("isn't one of the tables shared"), "{sql}: {e}");
    }
    // The owner isn't limited by it.
    db.set_role(Role::Owner);
    assert_eq!(db.query("SELECT count(*) FROM customers", &[]).unwrap().rows[0][0], Value::Integer(2));
}

/// Share a copy: only the chosen tables and columns, private ones masked, nothing of phai-sql's.
#[test]
fn a_copy_to_share() {
    let p = setup("mask-share");
    let db = Database::open(&p).unwrap();
    let dest = temp("mask-share-copy");
    db.share_copy(&dest, &[("customers", Some(&["id", "name", "phone"])), ("orders", None)], None).unwrap();
    assert!(db.share_copy(&dest, &[("orders", None)], None).is_err(), "it must not write over a file");
    assert!(db.share_copy(temp("mask-share-bad"), &[("_phai_audit", None)], None).is_err());
    common::integrity(&dest);
    let c = rusqlite::Connection::open(&dest).unwrap();
    let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_schema ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(tables, ["customers", "orders"]);
    let rows = common::rows_sqlite(&c, "SELECT * FROM customers ORDER BY id");
    assert_eq!(rows, ["1|'สมชาย'|'081*****78'", "2|'Anna'|'089*****32'"]);
    assert_eq!(common::rows_sqlite(&c, "SELECT count(*), sum(total) FROM orders"), ["3|245.5"]);
    let raw = String::from_utf8_lossy(&std::fs::read(&dest).unwrap()).into_owned();
    clean("the shared copy", &raw);
}

/// The owner's exception: exact-match lookups of one private column, a few a minute.
#[test]
fn exact_match_lookups_when_the_owner_allows_them() {
    let p = setup("mask-lookups");
    {
        let owner = Database::open_writable(&p).unwrap();
        owner.execute("ALTER TABLE _phai_columns ADD COLUMN lookups_per_minute INTEGER; UPDATE _phai_columns SET lookups_per_minute = 3 WHERE \"column\" = 'phone';", &[]).unwrap();
    }
    let db = ai(&p);
    let r = db.query("SELECT id, name, phone FROM customers WHERE phone = '0812345678'", &[]).unwrap();
    assert_eq!(r.rows, vec![vec![Value::Integer(1), Value::Text("สมชาย".into()), Value::Text("081*****78".into())]]);
    assert_eq!(db.query("SELECT count(*) FROM customers WHERE id > 0 AND phone = ?", &[Value::Text("0000000000".into())]).unwrap().rows[0][0], Value::Integer(0));
    assert_eq!(db.query("SELECT id FROM customers WHERE ? = phone", &[Value::Text(REAL[1].into())]).unwrap().rows.len(), 1);
    // The fourth in a minute is refused.
    let e = db.query("SELECT id FROM customers WHERE phone = '0812345678'", &[]).unwrap_err().to_string();
    assert!(e.contains("limited to 3 a minute"), "{e}");
    // Only exact matches, only as an AND-ed condition of the statement's own WHERE, only for that column.
    for sql in ["SELECT id FROM customers WHERE phone LIKE '081%'", "SELECT id FROM customers WHERE phone = '1' OR id = 2", "SELECT id FROM customers WHERE email = 'x'", "SELECT id FROM orders WHERE customer_id IN (SELECT id FROM customers WHERE phone = '1')", "SELECT id FROM customers WHERE phone = national_id"] {
        let e = db.query(sql, &[]).unwrap_err().to_string();
        assert!(e.contains("private"), "{sql}: {e}");
    }
}
