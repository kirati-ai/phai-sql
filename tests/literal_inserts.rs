//! INSERTs written out with their values (no parameters), as PHP without prepare and dump imports
//! send them. After the first of a shape, their values are taken from the text without parsing
//! (dml::mask_values, literal_shapes): every kind of value, the same shape with values of other
//! types, and the texts that must go the usual way, each statement run alone on SQLite and here.

mod common;
use common::Pair;

fn run_all(p: &Pair, stmts: &[String]) {
    // Twice: the first time learns each shape, the second takes the values from the text.
    for round in 0..2 {
        for s in stmts {
            let s = s.replace("{r}", &round.to_string());
            p.run(&s);
        }
    }
}

#[test]
fn values_of_every_kind() {
    let p = Pair::new("lit-kinds");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, a, b TEXT, c REAL, d INTEGER, e BLOB, f NUMERIC)");
    let vals = [
        "1", "-1", "0", "-0", "+5", "1.5", "-1.5", ".5", "5.", "1e3", "1E-3", "-2.5e+2", "9223372036854775807", "9223372036854775808",
        "-9223372036854775808", "-9223372036854775809", "0x10", "0xFFFFFFFFFFFFFFFF", "'x'", "''", "'it''s'", "'สวัสดี'", "'12'", "' 12 '",
        "'1e3'", "x'00ff'", "x''", "X'AB'", "NULL", "null", "TRUE", "FALSE", "- 7", "(-3)", "((4))", "1 + 2", "-x'01'", "abs(-4)",
        "'a' || 'b'", "CAST(1 AS TEXT)", "'-5'", "-'5'",
    ];
    let mut stmts = Vec::new();
    for (k, v) in vals.iter().enumerate() {
        for col in ["a", "b", "c", "d", "e", "f"] {
            stmts.push(format!("INSERT INTO t(id, {col}) VALUES ({{r}}{k:03}{}, {v})", col.as_bytes()[0] - b'a'));
        }
    }
    run_all(&p, &stmts);
    p.same("SELECT id, a, typeof(a), b, typeof(b), c, typeof(c), d, typeof(d), e, typeof(e), f, typeof(f) FROM t ORDER BY id");
    p.finish();
}

#[test]
fn one_shape_values_of_other_types() {
    let p = Pair::new("lit-shape");
    p.run("CREATE TABLE t(a, b NOT NULL, c TEXT UNIQUE, d INTEGER CHECK (d IS NULL OR d >= 0))");
    let rows = [
        "(1, 'x', 'c1', 1)", "('1', 2.5, 'c2', NULL)", "(x'01', -3, 'c3', 4)", "(NULL, 'y', 'c4', 0)", "(1.0, x'', 'c5', 7)",
        "(1, NULL, 'c6', 1)", "(1, 'z', 'c1', 1)", "(1, 'z', 'c7', -1)", "(1, 'z', 'c8', '5')", "(1, 'z', 'c9', 'abc')",
    ];
    let mut stmts: Vec<String> = rows.iter().map(|r| format!("INSERT OR IGNORE INTO t VALUES {r}")).collect();
    stmts.extend(rows.iter().map(|r| format!("insert into t values {}", r.replace("'c", "'k{r}"))));
    for round in 0..2 {
        for s in &stmts {
            let s = s.replace("{r}", &round.to_string());
            // Constraint failures must fail alike (the plain INSERTs), or be skipped alike (OR IGNORE).
            let a = p.c.execute_batch(&s).map_err(|e| e.to_string());
            let b = p.db.execute(&s, &[]).map(|_| ()).map_err(|e| e.to_string());
            assert_eq!(a.is_ok(), b.is_ok(), "{s}\n  SQLite: {a:?}\n  phai-sql: {b:?}");
            if let (Err(x), Err(y)) = (&a, &b) {
                let x = x.split(" in ").next().unwrap_or(x);
                assert!(y.contains(x), "{s}\n  SQLite: {x}\n  phai-sql: {y}");
            }
        }
    }
    p.same("SELECT rowid, a, typeof(a), b, typeof(b), c, d, typeof(d) FROM t ORDER BY rowid");
    p.finish();
}

#[test]
fn texts_that_go_the_usual_way() {
    let p = Pair::new("lit-usual");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, \"col 1\", [x2], `y3`, z4)");
    p.run("CREATE TABLE log(n)");
    p.run("CREATE TRIGGER tr AFTER INSERT ON t BEGIN INSERT INTO log VALUES (new.id); END");
    let stmts: Vec<String> = [
        "INSERT INTO t(id, \"col 1\") VALUES ({r}01, 'a') -- a comment",
        "INSERT INTO t(id, [x2]) VALUES ({r}02, /* here */ 'b')",
        "INSERT INTO t(id, `y3`) VALUES ({r}03, 'c');",
        "INSERT INTO t(id, z4) VALUES ({r}04, 'd'); INSERT INTO t(id, z4) VALUES ({r}05, 'e')",
        "INSERT INTO t(id, z4) VALUES ({r}06, 'f'), ({r}07, 'g')",
        "INSERT INTO t(id, z4) SELECT {r}08, 'h'",
        "INSERT INTO t(id, z4) VALUES ({r}09, 5 - 3)",
        "INSERT INTO t(id, z4) VALUES ({r}10, (SELECT count(*) FROM t))",
        "INSERT OR REPLACE INTO t(id, z4) VALUES ({r}11, 'i')",
        "INSERT INTO t(id, z4) VALUES ({r}12, 'j') RETURNING id",
        "INSERT INTO t DEFAULT VALUES",
        "REPLACE INTO t(id, z4) VALUES ({r}13, 'k')",
        "  INSERT   INTO t(id,z4)VALUES({r}14,'l')",
        "INSERT INTO t(id, z4) VALUES ({r}15, 'semi;colon')",
        "INSERT INTO t(id, z4) VALUES ({r}16, '-- not a comment')",
        "INSERT INTO t(id, z4) VALUES ({r}17, 'a''b')",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    run_all(&p, &stmts);
    p.same("SELECT * FROM t ORDER BY id");
    p.same("SELECT n FROM log ORDER BY rowid");
    p.finish();
}

/// A kept shape across schema changes: a column added, the table dropped and made again with
/// other columns, a trigger added (which the fast path must not skip).
#[test]
fn shapes_across_schema_changes() {
    let p = Pair::new("lit-schema");
    p.run("CREATE TABLE t(a, b)");
    let ins = |k: i64| format!("INSERT INTO t(a, b) VALUES ({k}, 'v{k}')");
    for k in 0..3 {
        p.run(&ins(k));
    }
    p.run("ALTER TABLE t ADD COLUMN c DEFAULT 'dflt'");
    for k in 3..6 {
        p.run(&ins(k));
    }
    p.run("CREATE TABLE log(x)");
    p.run("CREATE TRIGGER tr AFTER INSERT ON t BEGIN INSERT INTO log VALUES (new.a); END");
    for k in 6..9 {
        p.run(&ins(k));
    }
    p.run("DROP TABLE t");
    p.run("CREATE TABLE t(b TEXT, a INTEGER, extra NOT NULL DEFAULT 7)");
    for k in 9..12 {
        p.run(&ins(k));
    }
    p.same("SELECT * FROM t ORDER BY rowid");
    p.same("SELECT * FROM log ORDER BY rowid");
    p.finish();
}

/// 3,000 INSERTs of one shape with random written-out values of every form: all but the first
/// take their values from the text, and must store what SQLite stores.
#[test]
fn random_values_one_shape() {
    struct Rng(u64);
    impl Rng {
        fn n(&mut self, k: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % k
        }
    }
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let mut value = |r: &mut Rng| -> String {
        let digits = |r: &mut Rng, n: u64| (0..1 + r.n(n)).map(|_| char::from(b'0' + r.n(10) as u8)).collect::<String>();
        let sign = |r: &mut Rng| if r.n(3) == 0 { "-" } else { "" };
        match r.n(12) {
            0 => "NULL".into(),
            1 => format!("{}{}", sign(r), digits(r, 19)),
            2 => format!("{}{}.{}", sign(r), digits(r, 8), digits(r, 8)),
            3 => format!("{}{}e{}{}", sign(r), digits(r, 4), sign(r), digits(r, 2)),
            4 => format!("{}.{}", sign(r), digits(r, 6)),
            5 => format!("{}{}.", sign(r), digits(r, 6)),
            6 => {
                let pool = ["a", "'", "''", "ก", "สวัสดี", " ", "1", "-", "e", ";", "--", "/*", "x", "\u{1F600}", "\\"];
                let s: String = (0..r.n(8)).map(|_| pool[r.n(pool.len() as u64) as usize]).collect();
                format!("'{}'", s.replace('\'', "''"))
            }
            7 => format!("x'{}'", (0..r.n(6)).map(|_| format!("{:02x}", r.n(256))).collect::<String>()),
            8 => format!("- {}", digits(r, 18)),
            9 => ["9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "0", "-0", "-0.0"][r.n(7) as usize].into(),
            10 => format!("'{}{}'", sign(r), digits(r, 5)),
            _ => format!("{}{}", sign(r), digits(r, 3)),
        }
    };
    let p = Pair::new("lit-random");
    p.run("CREATE TABLE t(a, b TEXT, c REAL, d INTEGER, e NUMERIC)");
    for _ in 0..3000 {
        let v: Vec<String> = (0..5).map(|_| value(&mut r)).collect();
        p.run(&format!("INSERT INTO t(a, b, c, d, e) VALUES ({})", v.join(", ")));
    }
    p.same("SELECT rowid, a, typeof(a), b, typeof(b), c, typeof(c), d, typeof(d), e, typeof(e) FROM t ORDER BY rowid");
    p.finish();
}
