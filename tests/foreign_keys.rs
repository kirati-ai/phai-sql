//! Foreign keys (sqlite.org/foreignkeys.html), with SQLite as the referee: the same statements,
//! with `PRAGMA foreign_keys = ON`, run by phai-sql on one file and by SQLite on another. Each must
//! succeed or fail on both (with the same message), and in the end both files must hold the same
//! rows, with phai-sql's passing integrity_check.

use phai_sql::{Database, Value};
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-fk-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn key(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(r) => format!("{r:?}"),
        ValueRef::Text(t) => format!("'{}'", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("x{}", b.len()),
    }
}

fn ours_key(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) => format!("{r:?}"),
        Value::Text(t) => format!("'{t}'"),
        Value::Blob(b) => format!("x{}", b.len()),
    }
}

/// Every table's rows by rowid, read by SQLite.
fn contents(path: &Path) -> Vec<String> {
    let c = Connection::open(path).unwrap();
    let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    let mut out = Vec::new();
    for t in tables {
        let mut st = c.prepare(&format!("SELECT rowid, * FROM \"{t}\" ORDER BY rowid")).unwrap();
        let n = st.column_count();
        out.push(format!("table {t}"));
        for row in st.query_map([], |r| Ok((0..n).map(|i| key(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap() {
            out.push(row.unwrap());
        }
    }
    out
}

fn integrity(path: &Path) {
    let c = Connection::open(path).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok", "integrity_check of {}", path.display());
}

/// A query's rows from SQLite and from phai-sql, as text.
fn rows_sqlite(c: &Connection, sql: &str) -> Vec<String> {
    let mut st = c.prepare(sql).unwrap();
    let n = st.column_count();
    st.query_map([], |r| Ok((0..n).map(|i| key(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().map(|r| r.unwrap()).collect()
}

fn rows_ours(db: &Database, sql: &str) -> Vec<String> {
    db.query(sql, &[]).unwrap().rows.iter().map(|r| r.iter().map(ours_key).collect::<Vec<_>>().join("|")).collect()
}

/// The two files, side by side.
struct Pair {
    name: String,
    ours: PathBuf,
    theirs: PathBuf,
    c: Connection,
    db: Database,
}

impl Pair {
    fn new(name: &str) -> Pair {
        let (ours, theirs) = (temp(&format!("{name}-ours")), temp(&format!("{name}-theirs")));
        let c = Connection::open(&theirs).unwrap();
        c.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE _seed(x); DROP TABLE _seed;").unwrap();
        drop(c);
        std::fs::copy(&theirs, &ours).unwrap();
        let c = Connection::open(&theirs).unwrap();
        let db = Database::open_writable(&ours).unwrap();
        let p = Pair { name: name.into(), ours, theirs, c, db };
        p.run("PRAGMA foreign_keys = ON");
        p
    }

    /// Runs on both; both must succeed, or fail with the same message.
    fn run(&self, sql: &str) {
        let a = self.c.execute_batch(sql).map_err(|e| match e {
            rusqlite::Error::SqliteFailure(_, Some(m)) => m,
            e => e.to_string(),
        });
        let b = self.db.execute(sql, &[]).map(|_| ()).map_err(|e| e.to_string().trim_start_matches("SQL error: ").to_string());
        match (&a, &b) {
            (Ok(()), Ok(())) => {}
            (Err(x), Err(y)) => assert!(y.contains(x.as_str()), "{}: {sql}\n  SQLite: {x}\n  phai-sql: {y}", self.name),
            _ => panic!("{}: {sql}\n  SQLite: {a:?}\n  phai-sql: {b:?}", self.name),
        }
    }

    /// A query must give the same rows on both.
    fn same(&self, sql: &str) {
        assert_eq!(rows_sqlite(&self.c, sql), rows_ours(&self.db, sql), "{}: {sql}", self.name);
    }

    /// Both files hold the same rows; ours passes integrity_check.
    fn finish(self) {
        let Pair { name, ours, theirs, c, db } = self;
        drop(db);
        drop(c);
        integrity(&ours);
        assert_eq!(contents(&theirs), contents(&ours), "{name}: the files differ");
    }
}

#[test]
fn a_child_needs_its_parent() {
    let p = Pair::new("basic");
    p.run("CREATE TABLE artist(id INTEGER PRIMARY KEY, name TEXT)");
    p.run("CREATE TABLE track(id INTEGER PRIMARY KEY, title TEXT, artist INTEGER REFERENCES artist(id))");
    p.run("INSERT INTO artist VALUES (1, 'Dean Martin'), (2, 'Frank Sinatra')");
    p.run("INSERT INTO track VALUES (11, 'That''s Amore', 1), (12, 'Christmas Blues', 1), (13, 'My Way', 2)");
    p.run("INSERT INTO track VALUES (14, 'Mr. Bojangles', 3)");
    p.run("INSERT INTO track VALUES (14, 'Mr. Bojangles', NULL)");
    p.run("UPDATE track SET artist = 3 WHERE title = 'Mr. Bojangles'");
    p.run("INSERT INTO artist VALUES (3, 'Sammy Davis Jr.')");
    p.run("UPDATE track SET artist = 3 WHERE title = 'Mr. Bojangles'");
    p.run("DELETE FROM artist WHERE name = 'Frank Sinatra'");
    p.run("DELETE FROM track WHERE title = 'My Way'");
    p.run("DELETE FROM artist WHERE name = 'Frank Sinatra'");
    p.run("UPDATE artist SET id = 4 WHERE name = 'Dean Martin'");
    // One statement that leaves things right at its end is fine.
    p.run("INSERT INTO track SELECT 20, 'later', 9 UNION ALL SELECT 21, 'x', 1");
    p.same("PRAGMA foreign_key_list(track)");
    p.same("PRAGMA foreign_key_check");
    p.finish();
}

#[test]
fn actions_on_delete_and_update() {
    let p = Pair::new("actions");
    p.run("CREATE TABLE p(a INTEGER PRIMARY KEY, b TEXT UNIQUE)");
    p.run("CREATE TABLE cascade(x INTEGER REFERENCES p ON DELETE CASCADE ON UPDATE CASCADE, y TEXT)");
    p.run("CREATE TABLE setnull(x INTEGER REFERENCES p(a) ON DELETE SET NULL ON UPDATE SET NULL)");
    p.run("CREATE TABLE setdef(x INTEGER DEFAULT 2 REFERENCES p(a) ON DELETE SET DEFAULT ON UPDATE SET DEFAULT)");
    p.run("CREATE TABLE restrict_(x TEXT REFERENCES p(b) ON DELETE RESTRICT ON UPDATE RESTRICT)");
    p.run("INSERT INTO p VALUES (1, 'one'), (2, 'two'), (3, 'three'), (4, 'four')");
    p.run("INSERT INTO cascade VALUES (1, 'a'), (1, 'b'), (3, 'c'), (NULL, 'd')");
    p.run("INSERT INTO setnull VALUES (1), (3), (3)");
    p.run("INSERT INTO setdef VALUES (1), (3), (4)");
    p.run("INSERT INTO restrict_ VALUES ('four')");
    p.run("DELETE FROM p WHERE a = 1");
    p.run("UPDATE p SET a = 30 WHERE a = 3");
    p.run("DELETE FROM p WHERE a = 4");
    p.run("UPDATE p SET b = 'FOUR' WHERE a = 4");
    p.run("DELETE FROM restrict_");
    p.run("DELETE FROM p WHERE a = 4");
    // SET DEFAULT to a parent that is gone is a violation.
    p.run("DELETE FROM p WHERE a = 2");
    p.run("DELETE FROM p");
    p.same("PRAGMA foreign_key_list(setdef)");
    p.finish();
}

#[test]
fn deferred_keys_wait_for_commit() {
    let p = Pair::new("deferred");
    p.run("CREATE TABLE parent(id INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE child(pid INTEGER REFERENCES parent DEFERRABLE INITIALLY DEFERRED)");
    p.run("BEGIN");
    p.run("INSERT INTO child VALUES (5)");
    p.run("COMMIT");
    p.run("INSERT INTO parent VALUES (5)");
    p.run("COMMIT");
    p.run("BEGIN");
    p.run("DELETE FROM parent");
    p.run("COMMIT");
    p.run("DELETE FROM child");
    p.run("COMMIT");
    // Outside a transaction a deferred key is checked when the statement ends.
    p.run("INSERT INTO child VALUES (6)");
    p.run("BEGIN");
    p.run("INSERT INTO child VALUES (7)");
    p.run("ROLLBACK");
    p.run("INSERT INTO child VALUES (NULL)");
    p.finish();
}

#[test]
fn a_tree_that_refers_to_itself() {
    let p = Pair::new("tree");
    p.run("CREATE TABLE node(id INTEGER PRIMARY KEY, up INTEGER REFERENCES node(id) ON DELETE CASCADE, name TEXT)");
    p.run("INSERT INTO node VALUES (1, 1, 'root')");
    p.run("INSERT INTO node VALUES (2, 1, 'a'), (3, 1, 'b'), (4, 2, 'a1'), (5, 4, 'a1x'), (6, 3, 'b1')");
    p.run("INSERT INTO node VALUES (7, 70, 'orphan')");
    p.run("UPDATE node SET up = 6 WHERE id = 2");
    p.run("DELETE FROM node WHERE id = 3");
    p.run("DELETE FROM node WHERE id = 1");
    p.same("SELECT id, up, name FROM node ORDER BY id");
    p.finish();
}

#[test]
fn composite_keys_and_mismatches() {
    let p = Pair::new("composite");
    p.run("CREATE TABLE song(album TEXT, disc INTEGER, n INTEGER, title TEXT, PRIMARY KEY(album, disc))");
    p.run("CREATE TABLE plays(album TEXT, disc INTEGER, at TEXT, FOREIGN KEY (album, disc) REFERENCES song(album, disc) ON UPDATE CASCADE)");
    p.run("INSERT INTO song VALUES ('Abbey Road', 1, 1, 'Come Together'), ('Abbey Road', 2, 1, 'Here Comes the Sun')");
    p.run("INSERT INTO plays VALUES ('Abbey Road', 1, 'mon'), ('Abbey Road', 2, 'tue'), ('Abbey Road', NULL, 'any')");
    p.run("INSERT INTO plays VALUES ('Abbey Road', 3, 'wed')");
    p.run("UPDATE song SET disc = 20 WHERE disc = 2");
    p.run("DELETE FROM song WHERE disc = 1");
    // A key on columns that aren't the parent's PRIMARY KEY or UNIQUE.
    p.run("CREATE TABLE bad(t TEXT REFERENCES song(title))");
    p.run("INSERT INTO bad VALUES ('x')");
    // A parent table that doesn't exist.
    p.run("CREATE TABLE lost(x REFERENCES nowhere(id))");
    p.run("INSERT INTO lost VALUES (1)");
    p.run("INSERT INTO lost VALUES (NULL)");
    p.same("PRAGMA foreign_key_list(plays)");
    p.finish();
}

#[test]
fn dropping_a_parent_table() {
    let p = Pair::new("drop");
    p.run("CREATE TABLE p(id INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE c(pid REFERENCES p(id))");
    p.run("CREATE TABLE d(pid REFERENCES p(id) ON DELETE CASCADE)");
    p.run("INSERT INTO p VALUES (1), (2)");
    p.run("INSERT INTO c VALUES (1)");
    p.run("INSERT INTO d VALUES (1), (2)");
    p.run("DROP TABLE p");
    p.run("DELETE FROM c");
    p.run("DROP TABLE p");
    p.finish();
}

#[test]
fn off_by_default_and_off_again() {
    let p = Pair::new("off");
    p.run("PRAGMA foreign_keys = OFF");
    p.same("PRAGMA foreign_keys");
    p.run("CREATE TABLE p(id INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE c(pid REFERENCES p(id))");
    p.run("INSERT INTO c VALUES (1)");
    p.run("PRAGMA foreign_keys = ON");
    p.same("PRAGMA foreign_keys");
    p.same("PRAGMA foreign_key_check");
    p.same("PRAGMA foreign_key_check(c)");
    p.run("INSERT INTO c VALUES (2)");
    // Inside a transaction the pragma changes nothing.
    p.run("BEGIN");
    p.run("PRAGMA foreign_keys = OFF");
    p.run("INSERT INTO c VALUES (3)");
    p.run("COMMIT");
    p.same("PRAGMA foreign_keys");
    p.finish();
}

/// Random statements on a parent, a child with CASCADE / SET NULL and a child with NO ACTION,
/// some of them failing, checked against SQLite after each.
#[test]
fn random_changes_with_foreign_keys() {
    let p = Pair::new("random");
    p.run("CREATE TABLE p(id INTEGER PRIMARY KEY, code TEXT UNIQUE COLLATE NOCASE)");
    p.run("CREATE TABLE a(pid INTEGER REFERENCES p ON DELETE CASCADE ON UPDATE CASCADE, v INTEGER)");
    p.run("CREATE INDEX a_pid ON a(pid)");
    p.run("CREATE TABLE b(code TEXT REFERENCES p(code) ON DELETE SET NULL ON UPDATE CASCADE, v INTEGER)");
    p.run("CREATE TABLE n(pid INTEGER REFERENCES p(id), v INTEGER)");
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = |m: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % m
    };
    for step in 0..600 {
        let id = rnd(30);
        let code = ["ab", "AB", "cd", "Cd", "ef", "gh"][rnd(6) as usize];
        let sql = match rnd(12) {
            0 | 1 => format!("INSERT INTO p VALUES ({id}, '{code}{}')", rnd(5)),
            2 => format!("INSERT OR REPLACE INTO p VALUES ({id}, '{code}{}')", rnd(5)),
            3 => format!("INSERT INTO a VALUES ({id}, {})", rnd(100)),
            4 => format!("INSERT INTO b VALUES ('{code}{}', {})", rnd(5), rnd(100)),
            5 => format!("INSERT INTO n VALUES ({}, {})", if rnd(4) == 0 { "NULL".into() } else { id.to_string() }, rnd(100)),
            6 => format!("DELETE FROM p WHERE id = {id}"),
            7 => format!("UPDATE p SET id = {} WHERE id = {id}", rnd(30)),
            8 => format!("UPDATE p SET code = '{code}{}' WHERE id = {id}", rnd(5)),
            9 => format!("DELETE FROM n WHERE pid = {id}"),
            10 => format!("UPDATE n SET pid = {} WHERE v % 7 = {}", rnd(30), rnd(7)),
            _ => format!("DELETE FROM a WHERE v % 5 = {}", rnd(5)),
        };
        p.run(&sql);
        if step % 50 == 49 {
            for t in ["p", "a", "b", "n"] {
                p.same(&format!("SELECT rowid, * FROM {t} ORDER BY rowid"));
            }
            p.same("PRAGMA foreign_key_check");
        }
    }
    p.finish();
}
