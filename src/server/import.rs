//! A MySQL or MariaDB script (mysqldump's, phpMyAdmin's export, a hand-written .sql) put into a
//! phai-sql database as phai-sql-server would take it from a client, statement by statement: the
//! same translation (mysql.rs), ALTER TABLE plans (alter.rs) and ON UPDATE columns (mysql/updates.rs).
//! What only a connection means is left out, with a note: `CREATE DATABASE` and `USE` (the file is
//! the database), `LOCK TABLES`, `SET NAMES` and the like. The whole script is one transaction,
//! with foreign keys off while it runs (as mysqldump's own `SET FOREIGN_KEY_CHECKS = 0`) and
//! checked after; an error anywhere leaves the database as it was.
//!
//! TIMESTAMP: mysqldump writes them in UTC (`SET TIME_ZONE = '+00:00'`), and MySQL shows them in
//! the session's zone. phai-sql keeps a TIMESTAMP as written in its server's zone (docs/dialect.md,
//! 19), so the TIMESTAMP columns of the tables the script makes are moved from the script's zone
//! to `time_zone` (the zone the file will be served in). Rows put into a table that was there
//! before, with another zone, are refused.
//!
//! [`convert_mysql`] runs the same over a database in memory and gives the statements phai-sql
//! ran: the script in SQLite's SQL.

use super::{alter, mysql};
use crate::database::Database;
use crate::value::Value;

/// What an import did.
#[derive(Debug, Default, Clone)]
pub struct ImportReport {
    /// Statements of the script that ran.
    pub statements: usize,
    /// Tables the script made.
    pub tables: Vec<String>,
    /// What was left out, and why (once each).
    pub skipped: Vec<String>,
    /// Rows whose foreign key points at nothing, after the import (PRAGMA foreign_key_check).
    pub foreign_key_problems: usize,
}

/// Where an import stopped: the statement (counted from 1), its first words, and why.
#[derive(Debug, Clone)]
pub struct ImportError {
    pub statement: usize,
    pub sql: String,
    pub message: String,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "statement {}: {} ({})", self.statement, self.message, self.sql)
    }
}

impl std::error::Error for ImportError {}

/// The script's statements, as the mysql client splits them: at `;`, or at the delimiter a
/// `DELIMITER` line sets.
fn statements(script: &str) -> crate::Result<Vec<Vec<mysql::Tok>>> {
    let mut out = Vec::new();
    let mut delim = ";".to_string();
    let mut chunk = String::new();
    let flush = |chunk: &mut String, delim: &str, out: &mut Vec<Vec<mysql::Tok>>| -> crate::Result<()> {
        if delim == ";" {
            out.extend(mysql::split(mysql::tokens(chunk)?).into_iter().filter(|s| s.iter().any(|t| t.k != mysql::K::Space)));
        } else {
            for part in chunk.split(delim) {
                let t = mysql::tokens(part)?;
                if t.iter().any(|x| x.k != mysql::K::Space) {
                    out.push(t);
                }
            }
        }
        chunk.clear();
        Ok(())
    };
    for line in script.lines() {
        let trimmed = line.trim_start();
        // Byte 10 may fall inside a Thai letter (a column named in Thai at the start of a line).
        if trimmed.get(..10).is_some_and(|w| w.eq_ignore_ascii_case("DELIMITER ")) {
            flush(&mut chunk, &delim, &mut out)?;
            delim = trimmed[10..].trim().to_string();
            if delim.is_empty() {
                delim = ";".into();
            }
            continue;
        }
        chunk.push_str(line);
        chunk.push('\n');
    }
    flush(&mut chunk, &delim, &mut out)?;
    Ok(out)
}

fn bare(s: &str) -> String {
    s.trim_matches('"').trim_matches('`').trim_matches('\'').to_string()
}

/// The zone a `SET [SESSION] time_zone = '...'` names, if the statement is one.
fn time_zone_set(w: &[String], st: &[mysql::Tok]) -> Option<Option<i32>> {
    let i = w.iter().position(|x| x.trim_start_matches("@@").trim_start_matches("SESSION.").trim_start_matches("LOCAL.").eq_ignore_ascii_case("TIME_ZONE"))?;
    let v = st.iter().filter(|t| t.k != mysql::K::Space).nth(i + 2)?;
    let raw = v.t.trim_matches('\'');
    // A variable (@OLD_TIME_ZONE, as a dump ends with) says nothing of the rows: left as it was.
    if raw.eq_ignore_ascii_case("SYSTEM") {
        Some(None)
    } else {
        super::parse_time_zone(raw).map(Some)
    }
}

struct Run<'a> {
    db: &'a Database,
    zone: i32,
    report: ImportReport,
    record: Option<Vec<String>>,
    current_db: Option<String>,
    /// The zone the script's TIMESTAMPs are written in (its last SET time_zone; else `zone`).
    script_zone: i32,
    /// Tables there before the script.
    before: Vec<String>,
}

impl Run<'_> {
    fn note(&mut self, what: &str) {
        if !self.report.skipped.iter().any(|s| s == what) {
            self.report.skipped.push(what.to_string());
        }
    }

    fn exec(&mut self, sql: &str) -> crate::Result<()> {
        self.db.execute(sql, &[])?;
        if let Some(r) = &mut self.record {
            r.push(sql.to_string());
        }
        Ok(())
    }

    fn one(&mut self, st: Vec<mysql::Tok>) -> crate::Result<()> {
        let st = mysql::strip_current_db(st, self.current_db.as_deref());
        let w = mysql::words(&st);
        let w0 = w.first().map(String::as_str).unwrap_or("");
        let w1 = w.get(1).map(String::as_str).unwrap_or("");
        match w0 {
            "SET" => {
                if let Some(z) = time_zone_set(&w, &st) {
                    self.script_zone = z.unwrap_or(self.zone);
                }
                return Ok(());
            }
            "USE" => {
                self.current_db = st.iter().filter(|t| t.k != mysql::K::Space).nth(1).map(|t| bare(&t.t));
                self.note("USE: the file is the database");
                return Ok(());
            }
            "CREATE" | "DROP" | "ALTER" if w1 == "DATABASE" || w1 == "SCHEMA" => {
                if w0 == "CREATE" {
                    // CREATE DATABASE [IF NOT EXISTS] name: its tables' names may carry it.
                    self.current_db = w.iter().skip(2).find(|x| !matches!(x.as_str(), "IF" | "NOT" | "EXISTS")).map(|x| bare(x));
                }
                self.note("CREATE / DROP DATABASE: the file is the database");
                return Ok(());
            }
            "LOCK" | "UNLOCK" if w1 == "TABLES" || w1 == "TABLE" => return Ok(()),
            "FLUSH" => return Ok(()),
            "START" | "BEGIN" | "COMMIT" | "ROLLBACK" | "SAVEPOINT" | "RELEASE" => {
                self.note("the script's own transactions: the whole import is one");
                return Ok(());
            }
            "ALTER" if w.len() == 5 && w1 == "TABLE" && matches!(w[3].as_str(), "DISABLE" | "ENABLE") && w[4] == "KEYS" => return Ok(()),
            "CREATE" if w.iter().take(6).any(|x| matches!(x.as_str(), "PROCEDURE" | "FUNCTION" | "EVENT")) => {
                return Err(crate::Error::Unsupported("stored procedures, functions and events".into()));
            }
            _ => {}
        }
        if w0 == "ALTER" {
            if let Some(stmts) = alter::plan(self.db, &st)? {
                for s in stmts {
                    self.exec(&s)?;
                }
                self.report.statements += 1;
                return Ok(());
            }
        }
        // A TIMESTAMP put into a table that was there before, in another zone: refused.
        if w0 == "INSERT" || w0 == "REPLACE" {
            if self.script_zone != self.zone {
                let into = st.iter().filter(|t| matches!(t.k, mysql::K::Word | mysql::K::Name)).map(|t| bare(&t.t)).find(|n| self.before.iter().any(|b| b.eq_ignore_ascii_case(n)));
                if let Some(t) = into {
                    if self.db.table(&t).is_some_and(|tb| tb.columns.iter().any(|c| c.decl_type.to_ascii_lowercase().starts_with("timestamp"))) {
                        return Err(crate::Error::Unsupported(format!("rows with TIMESTAMPs in {} into {t}, a table there before, kept in {}", super::time_zone_text(self.script_zone), super::time_zone_text(self.zone))));
                    }
                }
            }
        }
        let db = self.db;
        let kinds = |name: &str| -> Vec<(String, Option<mysql::Store>)> { db.table(name).map(|t| t.columns.iter().map(|c| (c.name.clone(), mysql::store_kind(&c.decl_type))).collect()).unwrap_or_default() };
        let st = if st.iter().any(|x| x.k == mysql::K::Word && (x.t.to_ascii_uppercase().contains("CONCAT") || x.t.eq_ignore_ascii_case("CAST"))) {
            let named = st.clone();
            mysql::concat_decimals(st, &|q, c| mysql::decimal_scale(db, &named, q, c))
        } else {
            st
        };
        let st = mysql::store_values(st, &kinds)?;
        let table = |name: &str| -> Option<Vec<(String, String)>> { db.table(name).map(|t| t.columns.iter().map(|c| (c.name.clone(), c.decl_type.clone())).collect()) };
        let st = mysql::signed_casts(st, &table);
        let tcols = |name: &str| -> Option<Vec<String>> { db.table(name).map(|t| t.columns.iter().map(|c| c.name.clone()).collect()) };
        let st = mysql::left_to_right(st, &tcols)?;
        let cols = |name: &str| -> Vec<String> { db.table(name).map(|t| t.columns.iter().filter(|c| super::showcreate::on_update(c)).map(|c| c.name.clone()).collect()).unwrap_or_default() };
        let st = mysql::on_update(st, &cols)?;
        let st = mysql::order_limit(st, &|name: &str| mysql::limit_info(db, name))?;
        let is_col = |n: &str| db.tables().iter().any(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n)));
        let st = if w.iter().any(|x| x == "HAVING") { mysql::having_alone(st, &is_col)? } else { st };
        let cx = mysql::Ctx { db: self.current_db.as_deref(), user: "import", conn_id: 0, last_id: 0, version: super::VERSION, write: false };
        for s in mysql::translate(st, &cx)? {
            self.exec(&s)?;
        }
        self.report.statements += 1;
        Ok(())
    }

    /// The TIMESTAMP columns of the tables the script made, from the script's zone to `zone`.
    fn move_timestamps(&mut self) -> crate::Result<()> {
        let by = i64::from(self.zone) - i64::from(self.script_zone);
        if by == 0 {
            return Ok(());
        }
        for t in self.db.tables() {
            if self.before.iter().any(|b| b.eq_ignore_ascii_case(&t.name)) {
                continue;
            }
            for c in t.columns.iter().filter(|c| c.decl_type.to_ascii_lowercase().starts_with("timestamp")) {
                let q = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
                let col = q(&c.name);
                // The fraction of a second kept as written.
                self.exec(&format!(
                    "UPDATE {} SET {col} = datetime(substr({col}, 1, 19), '{by:+} seconds') || substr({col}, 20) WHERE {col} IS NOT NULL AND datetime(substr({col}, 1, 19)) IS NOT NULL",
                    q(&t.name)
                ))?;
            }
        }
        Ok(())
    }
}

fn run(db: &Database, script: &str, time_zone: i32, record: bool) -> Result<(ImportReport, Option<Vec<String>>), ImportError> {
    let at = |n: usize, sql: &str, e: &dyn std::fmt::Display| ImportError { statement: n, sql: sql.chars().take(200).collect(), message: e.to_string() };
    let stmts = statements(script).map_err(|e| at(0, "", &e))?;
    let before: Vec<String> = db.tables().into_iter().map(|t| t.name).collect();
    let mut r = Run { db, zone: time_zone, report: ImportReport::default(), record: record.then(Vec::new), current_db: None, script_zone: time_zone, before: before.clone() };
    // mysqldump's own way: foreign keys off while the rows go in (a child table may come first).
    let fk_on = db.query("PRAGMA foreign_keys", &[]).ok().and_then(|q| q.rows.first().and_then(|r| r.first().cloned())).is_some_and(|v| v == Value::Integer(1));
    let _ = db.execute("PRAGMA foreign_keys = OFF", &[]);
    let result = (|| -> Result<(), ImportError> {
        db.execute("BEGIN", &[]).map_err(|e| at(0, "BEGIN", &e))?;
        for (i, st) in stmts.into_iter().enumerate() {
            let text = mysql::join(&st);
            if let Err(e) = r.one(st) {
                let _ = db.execute("ROLLBACK", &[]);
                return Err(at(i + 1, &text, &e));
            }
        }
        r.move_timestamps().map_err(|e| at(0, "moving TIMESTAMPs to the file's zone", &e))?;
        r.report.foreign_key_problems = db.query("PRAGMA foreign_key_check", &[]).map(|q| q.rows.len()).unwrap_or(0);
        db.execute("COMMIT", &[]).map_err(|e| at(0, "COMMIT", &e))?;
        Ok(())
    })();
    if fk_on {
        let _ = db.execute("PRAGMA foreign_keys = ON", &[]);
    }
    result?;
    r.report.tables = db.tables().into_iter().map(|t| t.name).filter(|n| !before.contains(n) && !super::is_internal_table(n)).collect();
    Ok((r.report, r.record))
}

/// Runs a MySQL / MariaDB script on `db` as phai-sql-server would take it, as one transaction
/// (nothing changes if a statement fails). `time_zone`: seconds east of UTC the file will be
/// served in (phai-sql-server's `--time-zone`; 0 for UTC).
pub fn import_mysql(db: &Database, script: &str, time_zone: i32) -> Result<ImportReport, ImportError> {
    run(db, script, time_zone, false).map(|(r, _)| r)
}

/// A MySQL / MariaDB script as phai-sql's own SQL (SQLite's): the statements phai-sql runs for it,
/// found by running it over a database in memory.
pub fn convert_mysql(script: &str, time_zone: i32) -> Result<(String, ImportReport), ImportError> {
    let db = Database::in_memory().map_err(|e| ImportError { statement: 0, sql: String::new(), message: e.to_string() })?;
    let (report, sqls) = run(&db, script, time_zone, true)?;
    let mut out = String::new();
    for s in sqls.unwrap_or_default() {
        out.push_str(s.trim_end_matches(';'));
        out.push_str(";\n");
    }
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script as mysqldump 8.0 writes one (its header, a table with ON UPDATE and a TIMESTAMP,
    /// a child with a foreign key put in first, LOCK TABLES, DISABLE KEYS), and phpMyAdmin's
    /// ALTER TABLE keys after.
    const DUMP: &str = "-- MySQL dump 10.13  Distrib 8.0.27
/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!50503 SET NAMES utf8mb4 */;
/*!40103 SET @OLD_TIME_ZONE=@@TIME_ZONE */;
/*!40103 SET TIME_ZONE='+00:00' */;
/*!40014 SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0 */;
CREATE DATABASE /*!32312 IF NOT EXISTS*/ `shop` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;
USE `shop`;
DROP TABLE IF EXISTS `lines`;
CREATE TABLE `lines` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `order_id` int(11) NOT NULL,
  `qty` decimal(10,2) DEFAULT 0.00,
  PRIMARY KEY (`id`),
  KEY `order_id` (`order_id`),
  CONSTRAINT `lines_ibfk_1` FOREIGN KEY (`order_id`) REFERENCES `orders` (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
LOCK TABLES `lines` WRITE;
/*!40000 ALTER TABLE `lines` DISABLE KEYS */;
INSERT INTO `lines` VALUES (1,1,2.50),(2,1,1.00);
/*!40000 ALTER TABLE `lines` ENABLE KEYS */;
UNLOCK TABLES;
CREATE TABLE `orders` (
  `id` int(11) NOT NULL,
  `name` varchar(20) NOT NULL COMMENT 'ชื่อ',
  `made` timestamp NOT NULL DEFAULT current_timestamp(),
  `updated_at` timestamp NULL DEFAULT NULL ON UPDATE current_timestamp()
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
INSERT INTO `orders` VALUES (1,'ข้าว','2026-12-05 20:30:00',NULL);
ALTER TABLE `orders` ADD PRIMARY KEY (`id`);
DELIMITER ;;
/*!50003 CREATE*/ /*!50003 TRIGGER `orders_name` BEFORE INSERT ON `orders` FOR EACH ROW BEGIN SELECT 1; END */;;
DELIMITER ;
/*!40103 SET TIME_ZONE=@OLD_TIME_ZONE */;
";

    #[test]
    fn a_mysqldump_script() {
        let db = Database::in_memory().unwrap();
        let r = import_mysql(&db, DUMP, 7 * 3600).unwrap();
        assert_eq!(r.tables, ["lines", "orders"]);
        assert_eq!(r.foreign_key_problems, 0);
        assert!(r.skipped.iter().any(|s| s.starts_with("CREATE / DROP DATABASE")), "{:?}", r.skipped);
        let q = db.query("SELECT o.name, o.made, sum(l.qty) FROM orders o JOIN lines l ON l.order_id = o.id GROUP BY o.id", &[]).unwrap();
        // The TIMESTAMP from UTC (the dump's zone) to +07:00.
        assert_eq!(q.rows, [vec![Value::Text("ข้าว".into()), Value::Text("2026-12-06 03:30:00".into()), Value::Real(3.5)]]);
        // The key made by ALTER TABLE, the ON UPDATE column marked, the trigger there.
        let t = db.table("orders").unwrap();
        assert_eq!(t.primary_key, ["id"]);
        assert!(super::super::showcreate::on_update(&t.columns[3]));
        assert_eq!(db.query("SELECT count(*) FROM sqlite_schema WHERE type = 'trigger'", &[]).unwrap().rows[0][0], Value::Integer(1));
        assert_eq!(db.query("PRAGMA integrity_check", &[]).unwrap().rows[0][0], Value::Text("ok".into()));
    }

    /// A line starting with Thai (a column named in Thai, a Thai value): byte 10 falls inside a
    /// letter, which once stopped the importer (2026-12-12, the owner's sample shop).
    #[test]
    fn thai_at_the_start_of_a_line() {
        let db = Database::in_memory().unwrap();
        let script = "CREATE TABLE สินค้า (\n  id INT AUTO_INCREMENT PRIMARY KEY,\n  ชื่อ VARCHAR(100) NOT NULL\n);\nINSERT INTO สินค้า (ชื่อ) VALUES\n('ชาไทยเย็น'),\n('ข้าวเหนียวมะม่วง');\n";
        let r = import_mysql(&db, script, 0).unwrap();
        assert_eq!(r.statements, 2);
        let rows = db.query("SELECT ชื่อ FROM สินค้า ORDER BY id", &[]).unwrap().rows;
        assert_eq!(rows, [[Value::Text("ชาไทยเย็น".into())], [Value::Text("ข้าวเหนียวมะม่วง".into())]]);
    }

    #[test]
    fn nothing_changes_when_a_statement_fails() {
        let db = Database::in_memory().unwrap();
        db.execute("CREATE TABLE kept(a)", &[]).unwrap();
        let e = import_mysql(&db, "CREATE TABLE t (a INT);\nINSERT INTO t VALUES (1);\nINSERT INTO nowhere VALUES (2);\n", 0).unwrap_err();
        assert_eq!(e.statement, 3);
        assert!(e.message.contains("nowhere"), "{e}");
        assert!(db.table("t").is_none());
        assert!(db.table("kept").is_some());
        let e = import_mysql(&db, "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; END//\nDELIMITER ;\n", 0).unwrap_err();
        assert!(e.message.contains("stored procedures"), "{e}");
    }

    #[test]
    fn converted_as_phai_sql_runs_it() {
        let (sql, r) = convert_mysql("CREATE TABLE `t` (`id` int(11) unsigned NOT NULL AUTO_INCREMENT, `d` datetime DEFAULT NOW(), PRIMARY KEY (`id`)) ENGINE=InnoDB;\nINSERT INTO `t` (`d`) VALUES ('2026-12-06 10:00:00');\n", 0).unwrap();
        assert_eq!(r.statements, 2);
        assert!(sql.starts_with(r#"CREATE TABLE "t" ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "d" datetime DEFAULT CURRENT_TIMESTAMP"#), "{sql}");
        assert!(sql.contains(r#"INSERT INTO "t" ("d") VALUES ('2026-12-06 10:00:00');"#), "{sql}");
        // The converted script makes the same database on its own.
        let db = Database::in_memory().unwrap();
        db.execute(&sql, &[]).unwrap();
        assert_eq!(db.query("SELECT id, d FROM t", &[]).unwrap().rows, [vec![Value::Integer(1), Value::Text("2026-12-06 10:00:00".into())]]);
    }
}
