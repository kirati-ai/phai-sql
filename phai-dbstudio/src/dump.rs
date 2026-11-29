//! A database as a SQL script that makes it again (File > Export as SQL), as the sqlite3 shell's
//! `.dump` writes one for a file: `PRAGMA foreign_keys=OFF; BEGIN TRANSACTION;`, each table's
//! CREATE as sqlite_schema keeps it and its rows as INSERTs - every value through `quote()`, so
//! an integer stays an integer, a real a real, a blob a blob - then sqlite_sequence, the indexes,
//! views and triggers, `COMMIT;`. A server's tables are written with its own CREATE TABLE and its
//! own quoting (MySQL's QUOTE, PostgreSQL's quote_nullable). The script runs back with Run SQL
//! File, or in SQLite itself.

use phai_data::{Connection, Kind};

fn rows_of(c: &Connection, db: &str, sql: &str) -> Result<Vec<Vec<String>>, String> {
    Ok(c.query_all(Some(db).filter(|d| !d.is_empty()), sql)?.rows)
}

/// `name` quoted as an SQL identifier, as sqlite3's .dump does: bare when it is a plain word.
fn ident(name: &str) -> String {
    let plain = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('"', "\"\""))
    }
}

/// The script for database `db` of `c`.
pub fn dump(c: &Connection, db: &str) -> Result<String, String> {
    let mut out = String::new();
    if c.kind == Kind::Sqlite {
        out.push_str("PRAGMA foreign_keys=OFF;\nBEGIN TRANSACTION;\n");
        let schema = rows_of(c, db, "SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY rowid")?;
        let mut later = Vec::new();
        for r in &schema {
            let (ty, name, sql) = (r[0].as_str(), r[1].as_str(), r[3].as_str());
            if ty != "table" {
                later.push(format!("{sql};\n"));
                continue;
            }
            if name == "sqlite_sequence" {
                continue;
            }
            if name.starts_with("sqlite_") {
                continue;
            }
            out.push_str(&format!("{sql};\n"));
            out.push_str(&inserts(c, db, name, &format!("\"{}\"", name.replace('"', "\"\"")))?);
        }
        if schema.iter().any(|r| r[1] == "sqlite_sequence") {
            out.push_str("DELETE FROM sqlite_sequence;\n");
            out.push_str(&inserts(c, db, "sqlite_sequence", "sqlite_sequence")?);
        }
        for l in later {
            out.push_str(&l);
        }
        out.push_str("COMMIT;\n");
        return Ok(out);
    }
    for (table, view) in c.tables(db)? {
        if view {
            continue;
        }
        out.push_str(&format!("{};\n", c.create_sql(db, &table)?.trim_end().trim_end_matches(';')));
        out.push_str(&inserts(c, db, &table, &c.table_ref(db, &table))?);
    }
    Ok(out)
}

/// One table as a script that makes it again: its CREATE, its rows, and - for a file - its
/// indexes and triggers (Export on a table's tab).
pub fn dump_table(c: &Connection, db: &str, table: &str) -> Result<String, String> {
    if c.kind != Kind::Sqlite {
        let mut out = format!("{};\n", c.create_sql(db, table)?.trim_end().trim_end_matches(';'));
        out.push_str(&inserts(c, db, table, &c.table_ref(db, table))?);
        return Ok(out);
    }
    let rows = c.execute(None, "SELECT type, sql FROM sqlite_schema WHERE tbl_name = ?1 AND sql IS NOT NULL ORDER BY type = 'table' DESC, rowid", &[Some(table.to_string())])?.rows;
    let mut out = String::from("BEGIN TRANSACTION;\n");
    for r in &rows {
        out.push_str(&format!("{};\n", r[1]));
        if r[0] == "table" {
            out.push_str(&inserts(c, db, table, &format!("\"{}\"", table.replace('"', "\"\"")))?);
        }
    }
    out.push_str("COMMIT;\n");
    Ok(out)
}

/// The INSERTs of `table`'s rows, each value quoted by the database itself.
fn inserts(c: &Connection, db: &str, table: &str, from: &str) -> Result<String, String> {
    let def = c.table_def(db, table)?;
    if def.columns.is_empty() {
        return Ok(String::new());
    }
    let quoted: Vec<String> = def
        .columns
        .iter()
        .map(|col| {
            let q = c.q(&col.name);
            match c.kind {
                Kind::Postgres => format!("quote_nullable({q}::text)"),
                _ => format!("quote({q})"),
            }
        })
        .collect();
    let into = match c.kind {
        Kind::Sqlite => ident(table),
        _ => c.table_ref(db, table),
    };
    let mut out = String::new();
    for r in rows_of(c, db, &format!("SELECT {} FROM {from}", quoted.join(", ")))? {
        out.push_str(&format!("INSERT INTO {into} VALUES({});\n", r.join(",")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::file;
    use crate::source::tests::{scratch, sqlite_says};

    /// A file's dump made again - by phai-sql and by SQLite itself - gives the same tables, rows
    /// (types and all), indexes, views, triggers and AUTOINCREMENT counter.
    #[test]
    fn a_dump_makes_the_database_again() {
        let path = scratch("dump-from");
        let c = file(&path, None);
        c.query(
            None,
            "CREATE TABLE p (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, price REAL, pic BLOB, n);
             CREATE TABLE \"order line\" (pid INTEGER REFERENCES p(id), qty INTEGER);
             INSERT INTO p (name, price, pic, n) VALUES ('ปากกา ''น้ำเงิน''', 10.5, x'00ff10', 7), ('x', NULL, NULL, '7');
             INSERT INTO \"order line\" VALUES (1, 3);
             DELETE FROM p WHERE id = 2; INSERT INTO p (name) VALUES ('y');
             CREATE INDEX ix_p_name ON p(name);
             CREATE VIEW cheap AS SELECT name FROM p WHERE price < 20;
             CREATE TRIGGER t_qty AFTER INSERT ON \"order line\" BEGIN UPDATE p SET n = n + 1 WHERE id = NEW.pid; END;",
        )
        .unwrap();
        let script = dump(&c, "main").unwrap();
        assert!(script.starts_with("PRAGMA foreign_keys=OFF;\nBEGIN TRANSACTION;\n") && script.ends_with("COMMIT;\n"), "{script}");
        assert!(script.contains("INSERT INTO p VALUES(1,'ปากกา ''น้ำเงิน''',10.5,X'00FF10',7);"), "{script}");
        assert!(script.contains("INSERT INTO \"order line\" VALUES(1,3);"), "{script}");
        let look = "SELECT id, name, typeof(price), price, hex(pic), typeof(n) FROM p ORDER BY id";
        let want = c.query(None, look).unwrap().rows;
        // Made again by phai-sql.
        let again = scratch("dump-to");
        let d = file(&again, None);
        d.query(None, &script).unwrap();
        assert_eq!(d.query(None, look).unwrap().rows, want);
        assert_eq!(d.query(None, "SELECT seq FROM sqlite_sequence WHERE name = 'p'").unwrap().rows, vec![vec!["3".to_string()]]);
        assert_eq!(d.query(None, "SELECT type, name FROM sqlite_schema ORDER BY name").unwrap().rows, c.query(None, "SELECT type, name FROM sqlite_schema ORDER BY name").unwrap().rows);
        assert_eq!(sqlite_says(&again), "ok");
        // And by SQLite itself.
        let by_sqlite = scratch("dump-sqlite");
        let s = rusqlite::Connection::open(&by_sqlite).unwrap();
        s.execute_batch(&script).unwrap();
        let n: i64 = s.query_row("SELECT count(*) FROM p WHERE typeof(n) = 'integer'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        drop(s);
        for p in [path, again, by_sqlite] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// One table's dump, run into an empty file, gives the table, its rows and its index.
    #[test]
    fn a_table_alone() {
        let path = scratch("dump-table");
        let c = file(&path, None);
        c.query(None, "CREATE TABLE a (x INTEGER PRIMARY KEY, y TEXT); CREATE INDEX ix_a_y ON a(y); INSERT INTO a VALUES (1, 'หนึ่ง'), (2, NULL); CREATE TABLE b (z)").unwrap();
        let script = dump_table(&c, "main", "a").unwrap();
        assert!(!script.contains("CREATE TABLE b"), "{script}");
        let again = scratch("dump-table-to");
        let d = file(&again, None);
        d.query(None, &script).unwrap();
        assert_eq!(d.query(None, "SELECT x, y FROM a ORDER BY x").unwrap().rows, vec![vec!["1".to_string(), "หนึ่ง".to_string()], vec!["2".to_string(), "NULL".to_string()]]);
        assert_eq!(d.query(None, "SELECT name FROM sqlite_schema WHERE type = 'index'").unwrap().rows, vec![vec!["ix_a_y".to_string()]]);
        assert_eq!(sqlite_says(&again), "ok");
        for p in [path, again] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn names_quoted_only_when_they_need_it() {
        assert_eq!(ident("orders"), "orders");
        assert_eq!(ident("order line"), "\"order line\"");
        assert_eq!(ident("ลูกค้า"), "\"ลูกค้า\"");
        assert_eq!(ident("2x"), "\"2x\"");
    }
}
