//! Where the data is: a phai-sql file (a SQLite 3 file, encrypted as SQLCipher 4 when it has a
//! password), opened with phai-sql itself; or a MySQL / MariaDB or PostgreSQL server, through
//! phai-data, as Phai Studio's Server Explorer talks to one. Each call opens what it needs and
//! closes it again - nothing is held open behind the person's back.

use std::path::PathBuf;

use phai_sql::{Database, Key, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A file; `password` when it is encrypted.
    File { path: PathBuf, password: Option<String> },
    Server(phai_data::Connection),
}

/// A column of a table, as the explorer lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub ty: String,
    pub nullable: bool,
    /// `PRI` for the primary key's columns; empty otherwise.
    pub key: String,
    /// The default's SQL; empty for none (servers don't say).
    pub default: String,
}

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(b) => format!("x'{}'", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
    }
}

impl Source {
    /// How the explorer names it: the file's name, or `user@host:port (MySQL)`.
    pub fn label(&self) -> String {
        match self {
            Source::File { path, password } => {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
                if password.is_some() {
                    format!("{name} \u{1F512}")
                } else {
                    name
                }
            }
            Source::Server(c) => format!("{} ({})", c.label(), c.kind.name()),
        }
    }

    fn open(&self) -> Result<Database, String> {
        let Source::File { path, password } = self else { unreachable!("a server has no file") };
        let db = match password {
            Some(p) => Database::open_encrypted(path, &Key::Password(p.clone())),
            None => Database::open(path),
        };
        db.map_err(|e| e.to_string())
    }

    /// Connects and says what answered: `phai-sql, 3 tables`, or the server's version.
    pub fn test(&self) -> Result<String, String> {
        match self {
            Source::File { .. } => {
                let db = self.open()?;
                let n = db.tables().iter().filter(|t| !t.name.starts_with("sqlite_")).count();
                Ok(format!("phai-sql, {n} table(s)"))
            }
            Source::Server(c) => c.test().map(|v| format!("{} {v}", c.kind.name())),
        }
    }

    /// The databases in it: a file is one, `main`.
    pub fn databases(&self) -> Result<Vec<String>, String> {
        match self {
            Source::File { .. } => Ok(vec!["main".into()]),
            Source::Server(c) => c.databases(),
        }
    }

    /// The tables and views of `database`: name, and whether it is a view.
    pub fn tables(&self, database: &str) -> Result<Vec<(String, bool)>, String> {
        match self {
            Source::File { .. } => {
                let db = self.open()?;
                let r = db.query("SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name", &[]).map_err(|e| e.to_string())?;
                Ok(r.rows.iter().map(|row| (text(&row[0]), text(&row[1]) == "view")).collect())
            }
            Source::Server(c) => c.tables(database),
        }
    }

    /// A table's columns.
    pub fn columns(&self, database: &str, table: &str) -> Result<Vec<ColumnInfo>, String> {
        match self {
            Source::File { .. } => {
                let db = self.open()?;
                let r = db.query("SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)", &[Value::Text(table.into())]).map_err(|e| e.to_string())?;
                Ok(r.rows.iter().map(|row| ColumnInfo { name: text(&row[0]), ty: text(&row[1]), nullable: text(&row[2]) == "0", default: text(&row[3]), key: if text(&row[4]) != "0" { "PRI".into() } else { String::new() } }).collect())
            }
            Source::Server(c) => Ok(c.columns(database, table)?.into_iter().map(|c| ColumnInfo { name: c.name, ty: c.ty, nullable: c.nullable, key: c.key, default: String::new() }).collect()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("phai-dbstudio-{name}-{}.phdb", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn a_file_lists_its_tables_and_columns() {
        let path = file("plain");
        let db = Database::create(&path).unwrap();
        db.execute("CREATE TABLE customer (id INTEGER PRIMARY KEY, name TEXT NOT NULL, phone TEXT DEFAULT '-'); CREATE VIEW names AS SELECT name FROM customer", &[]).unwrap();
        drop(db);
        let s = Source::File { path: path.clone(), password: None };
        assert_eq!(s.test().unwrap(), "phai-sql, 1 table(s)");
        assert_eq!(s.tables("main").unwrap(), vec![("customer".to_string(), false), ("names".to_string(), true)]);
        let cols = s.columns("main", "customer").unwrap();
        assert_eq!(cols.len(), 3);
        assert_eq!((cols[0].name.as_str(), cols[0].key.as_str()), ("id", "PRI"));
        assert!(!cols[1].nullable && cols[2].nullable);
        assert_eq!(cols[2].default, "'-'");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_encrypted_file_needs_its_password() {
        let path = file("locked");
        let db = Database::create_encrypted(&path, &Key::Password("secret".into())).unwrap();
        db.execute("CREATE TABLE t (a)", &[]).unwrap();
        drop(db);
        assert!(Source::File { path: path.clone(), password: Some("wrong".into()) }.test().is_err());
        assert!(Source::File { path: path.clone(), password: None }.test().is_err());
        assert_eq!(Source::File { path: path.clone(), password: Some("secret".into()) }.test().unwrap(), "phai-sql, 1 table(s)");
        let _ = std::fs::remove_file(&path);
    }
}
