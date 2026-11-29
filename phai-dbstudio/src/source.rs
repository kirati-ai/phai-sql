//! Where the data is: a [`phai_data::Connection`] - a MySQL / MariaDB or PostgreSQL server, or a
//! file (`Kind::Sqlite`, the path in `host`, its password when it is encrypted). Files are opened
//! by phai-sql itself (engine.rs puts it in phai-data's place), so the explorer, the Table
//! Designer's CREATE and ALTER and everything after read and write them with phai-sql.

use phai_data::{Connection, Kind};

/// A connection to the file at `path`; `password` when it is encrypted.
pub fn file(path: &str, password: Option<&str>) -> Connection {
    Connection { kind: Kind::Sqlite, host: path.to_string(), password: password.unwrap_or_default().to_string(), ..Default::default() }
}

/// How the explorer names a connection: the file's name (a lock when it is encrypted), or
/// `user@host:port (MySQL)`.
pub fn label(c: &Connection) -> String {
    if c.kind != Kind::Sqlite {
        return format!("{} ({})", c.label(), c.kind.name());
    }
    let p = std::path::Path::new(&c.host);
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| c.host.clone());
    if c.password.is_empty() {
        name
    } else {
        format!("{name} \u{1F512}")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use phai_data::schema::{ColDef, FkDef, IndexDef, TableDef};

    /// A new file's path in the temp folder, gone if it was there.
    pub fn scratch(name: &str) -> String {
        crate::engine::install();
        let p = std::env::temp_dir().join(format!("phai-dbstudio-{name}-{}.phdb", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p.to_string_lossy().to_string()
    }

    /// What SQLite itself says of the file: `ok`, or what is wrong.
    pub fn sqlite_says(path: &str) -> String {
        let c = rusqlite::Connection::open(path).unwrap();
        c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap()
    }

    fn col(name: &str, ty: &str, pk: bool, auto: bool) -> ColDef {
        ColDef { name: name.into(), ty: ty.into(), nullable: !pk, pk, auto, was: None, ..Default::default() }
    }

    #[test]
    fn a_file_lists_its_tables_and_columns() {
        let path = scratch("plain");
        let c = file(&path, None);
        c.query(None, "CREATE TABLE customer (id INTEGER PRIMARY KEY, name TEXT NOT NULL, phone TEXT DEFAULT '-'); CREATE VIEW names AS SELECT name FROM customer").unwrap();
        assert_eq!(c.test().unwrap(), "phai-sql, 1 table(s)");
        assert_eq!(c.tables("main").unwrap(), vec![("customer".to_string(), false), ("names".to_string(), true)]);
        let d = c.table_def("main", "customer").unwrap();
        assert_eq!(d.columns.len(), 3);
        assert!(d.columns[0].pk);
        assert!(!d.columns[1].nullable && d.columns[2].nullable);
        assert_eq!(d.columns[2].default, "'-'");
        assert_eq!(sqlite_says(&path), "ok");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_encrypted_file_needs_its_password() {
        let path = scratch("locked");
        file(&path, Some("secret")).query(None, "CREATE TABLE t (a)").unwrap();
        assert!(file(&path, Some("wrong")).test().is_err());
        assert!(file(&path, None).test().is_err());
        assert_eq!(file(&path, Some("secret")).test().unwrap(), "phai-sql, 1 table(s)");
        let _ = std::fs::remove_file(&path);
    }

    /// The Table Designer's work end to end on a phai-sql file: two tables made from designs, a
    /// foreign key and an index between them, then a change SQLite can't ALTER - the table made
    /// anew with its rows kept - and SQLite finds the file sound after each.
    #[test]
    fn designs_made_and_changed_with_phai_sql() {
        let path = scratch("design");
        let c = file(&path, None);
        let mut cust = TableDef { name: "customers".into(), ..Default::default() };
        cust.columns = vec![col("id", "INTEGER", true, true), col("name", "TEXT", false, false)];
        c.query(None, &c.design_script("main", None, &cust).join(";\n")).unwrap();
        let mut ord = TableDef { name: "orders".into(), ..Default::default() };
        ord.columns = vec![col("id", "INTEGER", true, true), col("customer_id", "INTEGER", false, false), col("total", "REAL", false, false)];
        ord.indexes = vec![IndexDef { name: "ix_orders_customer".into(), columns: vec!["customer_id".into()], unique: false }];
        ord.fkeys = vec![FkDef { name: "fk".into(), columns: vec!["customer_id".into()], ref_table: "customers".into(), ref_columns: vec!["id".into()], on_delete: "CASCADE".into(), on_update: "NO ACTION".into() }];
        c.query(None, &c.design_script("main", None, &ord).join(";\n")).unwrap();
        c.query(None, "INSERT INTO customers (name) VALUES ('ไผ่'); INSERT INTO orders (customer_id, total) VALUES (1, 99.5);").unwrap();
        assert_eq!(sqlite_says(&path), "ok");
        let now = c.table_def("main", "orders").unwrap();
        assert_eq!(now.columns.len(), 3);
        assert!(now.columns[0].pk && now.columns[0].auto);
        assert_eq!(now.indexes, ord.indexes);
        assert_eq!(now.fkeys[0].ref_table, "customers");
        assert_eq!(now.fkeys[0].on_delete, "CASCADE");
        // A type changed and a column added NOT NULL with a default: made anew.
        let mut new = now.clone();
        new.columns[2].ty = "NUMERIC".into();
        new.columns.push(ColDef { name: "note".into(), ty: "TEXT".into(), nullable: false, default: "''".into(), ..Default::default() });
        let script = c.design_script("main", Some(&now), &new);
        assert!(script.iter().any(|s| s.starts_with("CREATE TABLE \"_phai_new_orders\"")), "{script:?}");
        c.query(None, &script.join(";\n")).unwrap();
        let after = c.table_def("main", "orders").unwrap();
        assert_eq!(after.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "customer_id", "total", "note"]);
        assert_eq!(after.columns[2].ty, "NUMERIC");
        assert_eq!(after.indexes.len(), 1, "the index made again");
        assert_eq!(c.query(None, "SELECT customer_id, total, note FROM orders").unwrap().rows, vec![vec!["1".to_string(), "99.5".to_string(), String::new()]], "the rows kept");
        // A column renamed and one added: ALTER TABLE, no copy.
        let mut renamed = after.clone();
        renamed.columns[3].name = "remark".into();
        renamed.columns.push(ColDef { name: "paid".into(), ty: "INTEGER".into(), nullable: true, ..Default::default() });
        let script = c.design_script("main", Some(&after), &renamed);
        assert_eq!(script, ["ALTER TABLE \"orders\" RENAME COLUMN \"note\" TO \"remark\"", "ALTER TABLE \"orders\" ADD COLUMN \"paid\" INTEGER"]);
        c.query(None, &script.join(";\n")).unwrap();
        assert_eq!(sqlite_says(&path), "ok");
        let _ = std::fs::remove_file(&path);
    }
}
