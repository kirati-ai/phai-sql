//! SQLite's limits (sqlite.org/limits.html; sqliteLimit.h of SQLite 3.54.1, the referee): each
//! one at the limit and one past it, on SQLite and on phai-sql. Past it both refuse with SQLite's
//! own words; at it both answer the same. docs/cert/engine.md, "ขีดจำกัด", lists each row with
//! the test that checks it. The depth of an expression is tests/deep_sql.rs's.
//!
//! What can only be reached by making a billion bytes (SQL that long, a string made that long by
//! `||` or a function) runs only with PHAI_LONG_LIMITS=1: about 3 GB of memory.

mod common;
use common::Pair;

/// `n` copies of `item`, joined by `sep`.
fn list(item: &str, sep: &str, n: usize) -> String {
    vec![item; n].join(sep)
}

/// Runs `sql` on both engines and gives what differs, if anything: both must answer, or both
/// refuse with SQLite's message.
fn differs(p: &Pair, sql: &str) -> Option<String> {
    let a = p.c.execute_batch(sql).map_err(|e| match e {
        rusqlite::Error::SqliteFailure(_, Some(m)) => m,
        e => e.to_string(),
    });
    // rusqlite adds where SQLite stopped: " in <sql> at offset N".
    let a = a.map_err(|m| m.find(&format!(" in {sql}")).map_or(m.clone(), |i| m[..i].to_string()));
    let b = p.db.execute(sql, &[]).map(|_| ()).map_err(|e| e.to_string());
    let short = if sql.len() > 80 { format!("{}... ({} bytes)", &sql[..80], sql.len()) } else { sql.to_string() };
    match (&a, &b) {
        (Ok(()), Ok(())) => None,
        (Err(x), Err(y)) if y.contains(x.as_str()) => None,
        _ => Some(format!("{short}\n    SQLite:   {a:?}\n    phai-sql: {b:?}")),
    }
}

/// Every statement the same on both, in order; all that differ told at once.
fn all_same(name: &str, sqls: &[String]) {
    let p = Pair::new(name);
    let out: Vec<String> = sqls.iter().filter_map(|s| differs(&p, s)).collect();
    assert!(out.is_empty(), "{name}: {} differ\n{}", out.len(), out.join("\n"));
}

fn from_terms(n: usize) -> String {
    format!("SELECT 1 FROM {}", (0..n).map(|i| format!("(SELECT 1) AS s{i}")).collect::<Vec<_>>().join(", "))
}

/// SQLITE_MAX_LENGTH, 1,000,000,000 bytes: refused before anything that size is made.
#[test]
fn length() {
    all_same(
        "limit-length",
        &[
            "SELECT zeroblob(1000000001)".into(),
            "SELECT randomblob(1000000001)".into(),
            "SELECT length(randomblob(5000000))".into(),
            "SELECT length(randomblob(0)), length(randomblob(-5))".into(),
            "SELECT printf('%1000000001d', 1)".into(),
            "SELECT printf('%.1000000001f', 1.0)".into(),
            "SELECT substr(zeroblob(1000000001), 1, 1)".into(),
        ],
    );
}

/// SQLITE_MAX_COLUMN, 2000: a table's columns, an index's, a result set (after `*`), ORDER BY,
/// GROUP BY, an UPDATE's SET list; ALTER TABLE ADD COLUMN on a full table.
#[test]
fn column() {
    let cols = |n: usize| (0..n).map(|i| format!("c{i}")).collect::<Vec<_>>().join(", ");
    all_same(
        "limit-column",
        &[
            format!("CREATE TABLE t2000 ({})", cols(2000)),
            format!("CREATE TABLE t2001 ({})", cols(2001)),
            format!("CREATE TABLE t1999 ({})", cols(1999)),
            format!("ALTER TABLE t1999 ADD COLUMN extra"),
            format!("ALTER TABLE t2000 ADD COLUMN extra"),
            format!("SELECT {}", list("1", ", ", 2000)),
            format!("SELECT {}", list("1", ", ", 2001)),
            format!("SELECT * FROM t2000, t2000 AS b"),
            format!("CREATE VIEW v2001 AS SELECT {}", list("1", ", ", 2001)),
            format!("SELECT * FROM (SELECT 1 AS a) ORDER BY {}", list("a", ", ", 2000)),
            format!("SELECT * FROM (SELECT 1 AS a) ORDER BY {}", list("a", ", ", 2001)),
            format!("SELECT a FROM (SELECT 1 AS a) GROUP BY {}", list("a", ", ", 2000)),
            format!("SELECT a FROM (SELECT 1 AS a) GROUP BY {}", list("a", ", ", 2001)),
            format!("CREATE INDEX i2000 ON t2000 ({})", list("c1", ", ", 2000)),
            format!("CREATE INDEX i2001 ON t2000 ({})", list("c1", ", ", 2001)),
            format!("VALUES ({})", list("1", ", ", 2001)),
            format!("INSERT INTO t2000 VALUES ({})", list("1", ", ", 2001)),
            format!("INSERT INTO t2000 VALUES ({0}), ({0})", list("1", ", ", 2001)),
            format!("INSERT INTO t2000 SELECT {}", list("1", ", ", 2001)),
            format!("UPDATE t2000 SET {}", (0..2000).map(|i| format!("c{i} = 1")).collect::<Vec<_>>().join(", ")),
            format!("UPDATE t2000 SET {}", (0..2001).map(|i| format!("c{} = 1", i % 2000)).collect::<Vec<_>>().join(", ")),
        ],
    );
}

/// SQLITE_MAX_COMPOUND_SELECT, 500 SELECTs joined by UNION, INTERSECT or EXCEPT (VALUES rows
/// are not counted).
#[test]
fn compound_select() {
    all_same(
        "limit-compound",
        &[
            list("SELECT 1", " UNION ALL ", 500),
            list("SELECT 1", " UNION ALL ", 501),
            list("SELECT 1", " UNION ", 501),
            list("SELECT 1", " EXCEPT ", 501),
            format!("SELECT * FROM ({})", list("SELECT 1", " UNION ALL ", 501)),
            format!("VALUES {}", list("(1)", ", ", 501)),
        ],
    );
}

/// SQLITE_MAX_FUNCTION_ARG, 1000, refused as the call is parsed (before "no such function").
#[test]
fn function_arg() {
    all_same(
        "limit-function-arg",
        &[
            format!("SELECT max({})", list("1", ", ", 1000)),
            format!("SELECT max({})", list("1", ", ", 1001)),
            format!("SELECT coalesce({})", list("1", ", ", 1001)),
            format!("SELECT nosuch({})", list("1", ", ", 1001)),
        ],
    );
}

/// SQLITE_MAX_VARIABLE_NUMBER, 32766: ?NNN past it or ?0, and more parameters than it.
#[test]
fn variable_number() {
    all_same(
        "limit-variable",
        &[
            "SELECT ?32766".into(),
            "SELECT ?32767".into(),
            "SELECT ?0".into(),
            "SELECT ?99999999999999999999".into(),
            format!("SELECT * FROM (SELECT 1) WHERE 1 IN ({})", list("?", ", ", 32766)),
            format!("SELECT * FROM (SELECT 1) WHERE 1 IN ({})", list("?", ", ", 32767)),
            "SELECT ?32766, :a".into(),
        ],
    );
}

/// SQLITE_MAX_LIKE_PATTERN_LENGTH, 50,000 bytes, refused when a row is matched; long patterns
/// within it never overflow the stack (GLOB's walk had one call a character of the pattern).
#[test]
fn like_pattern_length() {
    all_same(
        "limit-like",
        &[
            format!("SELECT 'a' LIKE '{}'", "%".repeat(50000)),
            format!("SELECT 'a' GLOB '{}'", "*".repeat(50000)),
            format!("SELECT 'a' GLOB '{}'", "a".repeat(50000)),
            format!("SELECT 'a' LIKE '{}'", "%".repeat(50001)),
            format!("SELECT 'a' GLOB '{}'", "*".repeat(50001)),
            format!("SELECT like('{}', 'a')", "%".repeat(50001)),
            format!("SELECT glob('{}', 'a')", "*".repeat(50001)),
            format!("SELECT NULL LIKE '{}'", "%".repeat(50001)),
            format!("CREATE TABLE lk(x); SELECT * FROM lk WHERE x LIKE '{}'", "%".repeat(50001)),
            format!("INSERT INTO lk VALUES ('a'); SELECT * FROM lk WHERE x LIKE '{}'", "%".repeat(50001)),
            // Many stars and a text that almost matches: time as pattern x text, not exponential.
            format!("SELECT '{}' GLOB '{}b'", "a".repeat(5000), "*a".repeat(200)),
        ],
    );
}

/// The tables of one join: more than 64 refused as it is planned; more than 200 FROM terms as it
/// is parsed.
#[test]
fn tables_in_a_join() {
    all_same("limit-join", &[from_terms(64), from_terms(65), from_terms(200), from_terms(201)]);
}

/// SQLITE_MAX_TRIGGER_DEPTH, 1000: a chain of ON DELETE CASCADE one row deeper than SQLite takes
/// is refused with its words, and nothing of the statement is kept. On a large stack (each level
/// holds a statement: about 16 KB in a debug build).
#[test]
fn trigger_depth() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for n in [1000usize, 1001] {
                let p = Pair::new(&format!("limit-trigger-{n}"));
                let setup = format!("PRAGMA foreign_keys = ON; CREATE TABLE p(id INTEGER PRIMARY KEY, parent REFERENCES p(id) ON DELETE CASCADE); INSERT INTO p VALUES (1, NULL); WITH RECURSIVE c(i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM c WHERE i < {n}) INSERT INTO p SELECT i, i - 1 FROM c;");
                p.c.execute_batch(&setup).unwrap();
                for s in setup.split(';').filter(|s| !s.trim().is_empty()) {
                    p.db.execute(s, &[]).unwrap();
                }
                assert_eq!(differs(&p, "DELETE FROM p WHERE id = 1"), None);
                p.same("SELECT count(*) FROM p");
                p.finish();
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The same chain on a 1 MiB stack: an answer or a clear refusal, never an overflow.
#[test]
fn trigger_depth_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let db = phai_sql::Database::in_memory().unwrap();
            db.execute("PRAGMA foreign_keys = ON", &[]).unwrap();
            db.execute("CREATE TABLE p(id INTEGER PRIMARY KEY, parent REFERENCES p(id) ON DELETE CASCADE)", &[]).unwrap();
            db.execute("INSERT INTO p VALUES (1, NULL)", &[]).unwrap();
            db.execute("WITH RECURSIVE c(i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM c WHERE i < 1000) INSERT INTO p SELECT i, i - 1 FROM c", &[]).unwrap();
            match db.execute("DELETE FROM p WHERE id = 1", &[]) {
                Ok(_) => {}
                Err(e) => assert!(e.to_string().contains("too deeply") || e.to_string().contains("nested too deep"), "{e}"),
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The page size (SQLITE_MAX_PAGE_SIZE, 65536): a size past it, or not a power of two, is ignored.
/// PRAGMA max_page_count is not supported yet: refused, clearly.
#[test]
fn page_size_and_count() {
    let p = Pair::new("limit-page");
    p.run("PRAGMA page_size = 131072");
    p.same("PRAGMA page_size");
    p.run("PRAGMA page_size = 3000");
    p.same("PRAGMA page_size");
    p.run("PRAGMA page_size = 65536");
    p.same("PRAGMA page_size");
    let e = p.db.execute("PRAGMA max_page_count", &[]).unwrap_err();
    assert!(matches!(e, phai_sql::Error::Unsupported(_)), "{e}");
}

/// What needs a billion bytes made: SQL that long, and strings made that long by `||` and by
/// functions. Only with PHAI_LONG_LIMITS=1 (about 3 GB of memory).
#[test]
fn length_made_long() {
    if std::env::var_os("PHAI_LONG_LIMITS").is_none() {
        eprintln!("skipped: set PHAI_LONG_LIMITS=1 (about 3 GB of memory)");
        return;
    }
    let mut sql = String::from("SELECT 1 ");
    sql.push_str(&" ".repeat(1_000_000_000));
    all_same("limit-long-sql", &[sql]);
    all_same(
        "limit-long-made",
        &[
            "SELECT length(printf('%.*c', 600000000, 'x') || printf('%.*c', 600000000, 'x'))".into(),
            "SELECT length(hex(zeroblob(500000001)))".into(),
            "SELECT length(replace(printf('%.*c', 600000000, 'x'), 'x', 'yy'))".into(),
        ],
    );
}
