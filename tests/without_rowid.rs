//! Writing WITHOUT ROWID tables (sqlite.org/withoutrowid.html), against SQLite: the same rows,
//! the same errors, and integrity_check ok on phai-sql's file (it checks the table's records and
//! every index entry, with the primary key at its end).

mod common;
use common::Pair;

#[test]
fn writing_without_rowid_tables() {
    let p = Pair::new("norowid");
    p.run("CREATE TABLE word(w TEXT PRIMARY KEY, n INT, note TEXT) WITHOUT ROWID");
    p.run("CREATE TABLE pair(a TEXT COLLATE NOCASE, b INT, v REAL, s TEXT UNIQUE, PRIMARY KEY (a, b DESC)) WITHOUT ROWID");
    p.run("CREATE INDEX pair_v ON pair(v)");
    p.run("CREATE INDEX word_n ON word(n, note)");
    p.run("INSERT INTO word VALUES ('ข้าว', 1, 'rice'), ('น้ำ', 2, 'water'), ('apple', 3, NULL), ('b', 2, 'bee')");
    p.run("INSERT INTO word VALUES ('apple', 9, 'dup')");
    p.run("INSERT OR IGNORE INTO word VALUES ('apple', 9, 'dup')");
    p.run("INSERT OR REPLACE INTO word VALUES ('apple', 9, 'replaced')");
    p.run("INSERT INTO word VALUES (NULL, 1, 'x')");
    p.run("INSERT INTO pair VALUES ('x', 1, 1.0, 's1'), ('X', 2, 2.5, 's2'), ('y', 1, 3, 's3'), ('x', 3, NULL, NULL)");
    p.run("INSERT INTO pair VALUES ('X', 1, 0, 's9')");
    p.run("INSERT INTO pair VALUES ('z', 1, 0, 's1')");
    p.run("INSERT OR REPLACE INTO pair VALUES ('z', 1, 0, 's1')");
    for _ in 0..6 {
        p.run("INSERT INTO pair SELECT a || b, b + 10, v * 2, s || a || b FROM pair");
    }
    p.run("INSERT INTO word SELECT w || n || zeroblob(0), n * 3, substr('long text ' || hex(zeroblob(900)), 1, 1500 + n) FROM word");
    // UPDATE, the key too.
    p.run("UPDATE word SET n = n + 100 WHERE w LIKE 'a%'");
    p.run("UPDATE word SET w = w || '!' WHERE n < 3");
    p.run("UPDATE word SET w = 'b' WHERE w = 'apple'");
    p.run("UPDATE OR REPLACE word SET w = 'b' WHERE w = 'apple'");
    p.run("UPDATE pair SET a = upper(a), v = v + 1 WHERE b < 15");
    p.run("UPDATE pair SET s = 's2' WHERE s = 's3'");
    p.same("UPDATE pair SET v = -v WHERE a = 'Y' RETURNING a, b, v");
    p.same("DELETE FROM pair WHERE b > 60 RETURNING a, b");
    p.run("DELETE FROM word WHERE n % 2 = 0");
    p.run("CREATE INDEX pair_s2 ON pair(s, v)");
    p.run("CREATE UNIQUE INDEX word_note ON word(note)");
    p.same("SELECT * FROM word ORDER BY w");
    p.same("SELECT * FROM pair ORDER BY a, b");
    p.same("SELECT a, b FROM pair WHERE a = 'x' ORDER BY b DESC");
    p.run("VACUUM");
    p.same("SELECT count(*), sum(b) FROM pair");
    p.run("DELETE FROM pair");
    p.same("SELECT count(*) FROM pair");
    p.finish();
}
