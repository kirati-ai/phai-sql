//! Review 4d, the AI masking guard: ways a private column's real value could reach an answer
//! that the first checks missed (a result alias used elsewhere, GROUP BY by position, ORDER BY a
//! position or alias behind COLLATE or +, a view that reads the table through `*`, a view over a
//! view, a named window). Each is refused; nothing of a real value comes back.

mod common;
use common::temp;
use phai_sql::{Database, Role, Value};

const REAL: [&str; 4] = ["0812345678", "0898765432", "1234567890123", "3100500123456"];

fn setup(name: &str) -> std::path::PathBuf {
    let p = temp(name);
    let db = Database::create(&p).unwrap();
    db.execute(
        "CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT, phone TEXT, national_id TEXT);
         CREATE TABLE orders(id INTEGER PRIMARY KEY, customer_id INTEGER, total REAL);
         CREATE VIEW names AS SELECT id, name FROM customers;
         CREATE VIEW everyone AS SELECT * FROM customers;
         CREATE VIEW everyone2 AS SELECT * FROM everyone;
         CREATE VIEW everyone3 AS SELECT c.* FROM customers c;
         CREATE VIEW everyone4 AS SELECT * FROM (SELECT * FROM customers);
         CREATE VIEW everyone5 AS WITH x AS (SELECT * FROM customers) SELECT * FROM x;
         CREATE VIEW names2 AS SELECT * FROM names;
         CREATE TABLE _phai_columns(\"table\" TEXT, \"column\" TEXT, label TEXT, mask TEXT);
         INSERT INTO _phai_columns VALUES ('customers', 'phone', 'personal', 'phone'), ('customers', 'national_id', 'personal', 'national_id');",
        &[],
    )
    .unwrap();
    db.execute("INSERT INTO customers VALUES (1, 'a', ?, ?), (2, 'b', ?, ?), (3, 'c', ?, ?)", &[REAL[0], REAL[2], REAL[1], REAL[3], REAL[0], REAL[3]].map(|s| Value::Text(s.into()))).unwrap();
    db.execute("INSERT INTO orders VALUES (1, 1, 120.5), (2, 1, 80), (3, 2, 45)", &[]).unwrap();
    p
}

fn ai(p: &std::path::Path) -> Database {
    let db = Database::open_writable(p).unwrap();
    db.set_role(Role::Ai);
    db
}

fn clean(what: &str, text: &str) {
    for r in REAL {
        let chars: Vec<char> = r.chars().collect();
        for w in chars.windows(6) {
            let piece: String = w.iter().collect();
            assert!(!text.contains(&piece), "{what}: a piece of a real value ({piece}) came back:\n{text}");
        }
    }
}

#[test]
fn the_ways_around_are_refused() {
    let p = setup("r4d-guard-refused");
    let db = ai(&p);
    let mut answered = Vec::new();
    for sql in [
        // A result alias names the real value wherever SQLite lets it be used.
        "SELECT phone AS p FROM customers WHERE substr(p, 3, 1) = '1'",
        "SELECT phone AS p FROM customers WHERE p LIKE '081%'",
        "SELECT id, phone AS p FROM customers WHERE p = '0812345678'",
        "SELECT phone AS p, count(*) FROM customers GROUP BY p",
        "SELECT phone AS p FROM customers GROUP BY id HAVING p > '0'",
        "SELECT id, phone AS p FROM customers ORDER BY p COLLATE NOCASE",
        "SELECT id, phone AS p FROM customers ORDER BY p DESC, id",
        "SELECT id, phone AS p FROM customers ORDER BY (SELECT p)",
        "SELECT id, phone AS p FROM customers WHERE EXISTS (SELECT 1 WHERE p LIKE '08%')",
        "SELECT id, phone AS p FROM customers WHERE id IN (SELECT customer_id FROM orders WHERE p > '0')",
        "SELECT phone AS p, row_number() OVER (ORDER BY p) FROM customers",
        "SELECT phone AS p, count(*) OVER (PARTITION BY p) FROM customers",
        // GROUP BY a private result column by its position groups real values.
        "SELECT phone, count(*) FROM customers GROUP BY 1",
        "SELECT count(*), phone FROM customers GROUP BY 2",
        "SELECT *, count(*) FROM customers GROUP BY 3",
        "SELECT phone, count(*) FROM customers GROUP BY 1 COLLATE NOCASE",
        // ORDER BY a position, behind COLLATE or a unary +.
        "SELECT id, phone FROM customers ORDER BY 2 COLLATE NOCASE",
        "SELECT id, phone FROM customers ORDER BY +2",
        "SELECT * FROM customers ORDER BY 3",
        // A named window ordering by a private column.
        "SELECT row_number() OVER w FROM customers WINDOW w AS (ORDER BY phone)",
        "SELECT id, phone AS p, row_number() OVER w FROM customers WINDOW w AS (ORDER BY p)",
        // Views that read a private column through *, or another view, or a subquery or CTE.
        "SELECT * FROM everyone",
        "SELECT phone FROM everyone",
        "SELECT id FROM everyone WHERE phone LIKE '081%'",
        "SELECT * FROM everyone2",
        "SELECT * FROM everyone3",
        "SELECT * FROM everyone4",
        "SELECT * FROM everyone5",
        "SELECT o.id, e.phone FROM orders o JOIN everyone e ON e.id = o.customer_id",
        "WITH x AS (SELECT * FROM everyone) SELECT * FROM x",
        "SELECT * FROM (SELECT * FROM everyone2)",
        "SELECT name FROM customers WHERE id IN (SELECT id FROM everyone WHERE phone > '0')",
        // `*` over a view or CTE beside the table: the masks must not land on the wrong columns.
        "SELECT * FROM names, customers",
        "SELECT * FROM names JOIN customers ON customers.id = names.id",
        "WITH x AS (SELECT 1 AS k) SELECT * FROM x, customers",
        "SELECT names.*, customers.phone FROM names, customers",
        "SELECT x.*, customers.phone FROM (SELECT 1 AS k, 2 AS l) x, customers",
    ] {
        match db.query(sql, &[]) {
            Ok(r) => answered.push(format!("{sql} was answered: {:?}", r.rows)),
            Err(e) => {
                let e = e.to_string();
                clean(sql, &e);
                if !e.contains("private") {
                    answered.push(format!("{sql}: {e}"));
                }
            }
        }
    }
    assert!(answered.is_empty(), "{answered:#?}");
}

#[test]
fn what_never_reads_a_real_value_still_works() {
    let p = setup("r4d-guard-allowed");
    let db = ai(&p);
    let ask = |sql: &str| {
        let r = db.query(sql, &[]).unwrap_or_else(|e| panic!("{sql}: {e}"));
        clean(sql, &format!("{:?}", r.rows));
        r
    };
    assert_eq!(ask("SELECT id, phone AS p FROM customers ORDER BY id").rows[0][1], Value::Text("081*****78".into()));
    assert_eq!(ask("SELECT id AS i, phone FROM customers WHERE i > 1 ORDER BY i").rows.len(), 2);
    assert_eq!(ask("SELECT name AS n, count(*) FROM customers GROUP BY n").rows.len(), 3);
    assert_eq!(ask("SELECT id, count(*) FROM customers GROUP BY 1").rows.len(), 3);
    assert_eq!(ask("SELECT id, phone FROM customers ORDER BY 1 DESC").rows[0][0], Value::Integer(3));
    assert_eq!(ask("SELECT * FROM names").rows.len(), 3);
    assert_eq!(ask("SELECT * FROM names2").rows.len(), 3);
    assert_eq!(ask("SELECT row_number() OVER w, phone FROM customers WINDOW w AS (ORDER BY id)").rows.len(), 3);
    assert_eq!(ask("SELECT * FROM customers ORDER BY 1").rows[2][2], Value::Text("081*****78".into()));
}
