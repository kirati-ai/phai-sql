//! ALTER TABLE in MySQL's forms that SQLite has no statement for, as tools send them
//! (phpMyAdmin's dumps add each table's keys after its rows: `ALTER TABLE t ADD PRIMARY KEY
//! (id)`, then `MODIFY id int NOT NULL AUTO_INCREMENT`).
//!
//! What changes a table's definition (ADD PRIMARY KEY, DROP PRIMARY KEY, MODIFY, CHANGE, ADD
//! CONSTRAINT ... FOREIGN KEY) rebuilds it, as SQLite's documentation does it
//! (lang_altertable.html, "making other kinds of table schema changes"): the table's definition
//! in MySQL's form (showcreate.rs) is changed, a new table is made from it, the rows are copied
//! in column order, the old table dropped, the new one renamed, its indexes made again. A row
//! the new definition refuses (a duplicate key) fails the statement, and nothing is left
//! changed. ADD KEY / INDEX / UNIQUE become CREATE INDEX, DROP INDEX / KEY DROP INDEX, ADD
//! COLUMN / DROP COLUMN / RENAME go to phai-sql's own; AUTO_INCREMENT = n sets the counter;
//! ENGINE and character sets as CREATE TABLE takes them. Anything else is refused.

use super::mysql::{self, Tok, K};
use super::showcreate;
use crate::database::Database;
use crate::error::{Error, Result};

fn refuse(what: impl Into<String>) -> Error {
    Error::Unsupported(what.into())
}

fn solid(t: &[Tok]) -> Vec<&Tok> {
    t.iter().filter(|x| x.k != K::Space).collect()
}

fn up(t: &Tok) -> String {
    t.t.to_ascii_uppercase()
}

fn bare(name: &str) -> String {
    name.trim_matches('"').replace("\"\"", "\"")
}

/// The statements that do `ALTER TABLE ...` (the tokens after the rewrite of strings and names),
/// or None when phai-sql's own ALTER TABLE can take it as it is.
pub(crate) fn plan(db: &Database, toks: &[Tok]) -> Result<Option<Vec<String>>> {
    let s = solid(toks);
    if s.len() < 4 || up(s[0]) != "ALTER" || up(s[1]) != "TABLE" {
        return Ok(None);
    }
    let table = bare(&s[2].t);
    // The actions, split at top-level commas.
    let start = toks.iter().position(|x| std::ptr::eq(x, s[2])).expect("seen") + 1;
    let mut actions: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut depth = 0;
    for x in &toks[start..] {
        if x.t == "(" {
            depth += 1;
        } else if x.t == ")" {
            depth -= 1;
        }
        if depth == 0 && x.k == K::Punct && x.t == "," {
            actions.push(Vec::new());
        } else {
            actions.last_mut().expect("one").push(x.clone());
        }
    }
    let actions: Vec<Vec<Tok>> = actions.into_iter().filter(|a| a.iter().any(|x| x.k != K::Space)).collect();
    // Only what phai-sql does itself (one RENAME / ADD COLUMN / DROP COLUMN, SQLite's forms):
    // left to it.
    let simple = actions.len() == 1 && {
        let a = solid(&actions[0]);
        let w0 = a.first().map(|x| up(x)).unwrap_or_default();
        let w1 = a.get(1).map(|x| up(x)).unwrap_or_default();
        (w0 == "RENAME" && (w1 == "TO" || w1 == "COLUMN" || w1 == "AS")) || (w0 == "DROP" && w1 == "COLUMN") || (w0 == "ADD" && w1 == "COLUMN" && !a.iter().any(|x| x.t.eq_ignore_ascii_case("FIRST") || x.t.eq_ignore_ascii_case("AFTER")))
    };
    if simple {
        return Ok(None);
    }
    let t = db.table(&table).ok_or_else(|| Error::Sql(format!("no such table: {table}")))?;
    let q = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
    let mut defs: Vec<String> = Vec::new();
    {
        // The table's definition in MySQL's form, as its lines.
        let create = showcreate::mysql_create(db, &t)?;
        let body = &create[create.find('(').expect("a body") + 1..create.rfind(')').expect("a body")];
        for line in body.lines() {
            let l = line.trim().trim_end_matches(',').to_string();
            if !l.is_empty() {
                defs.push(l);
            }
        }
    }
    let mut rebuild = false;
    let mut after: Vec<String> = Vec::new();
    let mut auto_increment: Option<i64> = None;
    let col_of = |def: &str| -> Option<String> { def.strip_prefix('`').and_then(|r| r.split_once('`')).map(|(n, _)| n.to_string()) };
    for a in &actions {
        let w = solid(a);
        let word = |i: usize| w.get(i).map(|x| up(x)).unwrap_or_default();
        let text_from = |i: usize| -> String {
            // MySQL's text again (names in backticks, strings as MySQL's), for the definition.
            let at = a.iter().position(|x| std::ptr::eq(x, w[i])).expect("seen");
            mysql::mysql_text(&a[at..])
        };
        match (word(0).as_str(), word(1).as_str()) {
            ("ADD", "PRIMARY") => {
                if defs.iter().any(|d| d.starts_with("PRIMARY KEY")) {
                    return Err(Error::Sql("Multiple primary key defined".into()));
                }
                defs.push(text_from(1));
                rebuild = true;
            }
            ("DROP", "PRIMARY") => {
                defs.retain(|d| !d.starts_with("PRIMARY KEY"));
                for d in defs.iter_mut() {
                    *d = d.replace(" AUTO_INCREMENT", "");
                }
                rebuild = true;
            }
            ("ADD", "CONSTRAINT") | ("ADD", "FOREIGN") => {
                if !w.iter().any(|x| x.t.eq_ignore_ascii_case("FOREIGN")) {
                    if w.iter().any(|x| x.t.eq_ignore_ascii_case("PRIMARY")) {
                        defs.push(text_from(1));
                        rebuild = true;
                        continue;
                    }
                    if w.iter().any(|x| x.t.eq_ignore_ascii_case("UNIQUE")) {
                        // ADD CONSTRAINT name UNIQUE [KEY] (cols): an index of that name.
                        let name = bare(&w[2].t);
                        let open = a.iter().position(|x| x.t == "(").ok_or_else(|| refuse("ADD CONSTRAINT UNIQUE needs columns"))?;
                        after.push(format!("CREATE UNIQUE INDEX {} ON {}{}", q(&name), q(&t.name), mysql::join(&a[open..])));
                        continue;
                    }
                    defs.push(text_from(1));
                    rebuild = true;
                    continue;
                }
                defs.push(text_from(1));
                rebuild = true;
            }
            ("ADD", "KEY") | ("ADD", "INDEX") | ("ADD", "UNIQUE") | ("ADD", "FULLTEXT") | ("ADD", "SPATIAL") => {
                if word(1) == "FULLTEXT" || word(1) == "SPATIAL" {
                    return Err(refuse(format!("{} indexes", word(1))));
                }
                // Through CREATE TABLE's own handling of a KEY inside it: the statement it makes.
                let def = text_from(1);
                let probe = format!("CREATE TABLE `{}` (x INT, {def})", t.name.replace('`', "``"));
                let made = mysql::translate(mysql::tokens(&probe)?, &mysql::Ctx { db: None, user: "", conn_id: 0, last_id: 0, version: "", write: false })?;
                after.extend(made.into_iter().skip(1));
            }
            ("DROP", "INDEX") | ("DROP", "KEY") => {
                let name = w.get(2).map(|x| bare(&x.t)).ok_or_else(|| refuse("DROP INDEX needs a name"))?;
                // The file's name of the key: `table.name` (mysql.rs key_name), or an older plain one.
                let file_name = db.indexes().into_iter().find(|ix| ix.table.eq_ignore_ascii_case(&t.name) && mysql::key_name(&t.name, &ix.name).eq_ignore_ascii_case(&name)).map_or(name, |ix| ix.name);
                after.push(format!("DROP INDEX {}", q(&file_name)));
            }
            ("DROP", "FOREIGN") => {
                // DROP FOREIGN KEY t_ibfk_n: the n-th foreign key, by the name SHOW CREATE gives.
                let name = w.get(3).map(|x| bare(&x.t)).ok_or_else(|| refuse("DROP FOREIGN KEY needs a name"))?;
                let before = defs.len();
                defs.retain(|d| !d.starts_with(&format!("CONSTRAINT `{name}` FOREIGN KEY")));
                if defs.len() == before {
                    return Err(Error::Sql(format!("Can't DROP FOREIGN KEY `{name}`; check that it exists")));
                }
                rebuild = true;
            }
            ("MODIFY", _) | ("CHANGE", _) => {
                let mut i = 1;
                if word(1) == "COLUMN" {
                    i = 2;
                }
                let old = w.get(i).map(|x| bare(&x.t)).ok_or_else(|| refuse("MODIFY needs a column"))?;
                let def_at = if word(0) == "CHANGE" { i + 1 } else { i };
                let mut def = text_from(def_at);
                if def.to_ascii_uppercase().contains(" FIRST") || def.to_ascii_uppercase().contains(" AFTER ") {
                    return Err(refuse("FIRST / AFTER in MODIFY or CHANGE (moving a column)"));
                }
                if word(0) == "MODIFY" {
                    def = format!("`{old}` {}", def.split_once(' ').map(|(_, r)| r).unwrap_or(""));
                }
                let pos = defs.iter().position(|d| col_of(d).is_some_and(|c| c.eq_ignore_ascii_case(&old))).ok_or_else(|| Error::Sql(format!("Unknown column '{old}' in '{}'", t.name)))?;
                let new = col_of(&def).unwrap_or_else(|| old.clone());
                if !new.eq_ignore_ascii_case(&old) {
                    // A rename: the table's own keys and foreign keys follow it, as MySQL's do.
                    // Another table's foreign key to it would have to change too: refused.
                    let others = db.query("SELECT name FROM sqlite_schema WHERE type = 'table'", &[])?;
                    for r in &others.rows {
                        let crate::value::Value::Text(o) = &r[0] else { continue };
                        if let Some(ot) = db.table(o) {
                            if ot.foreign_keys.iter().any(|fk| fk.parent.eq_ignore_ascii_case(&t.name) && (fk.parent_columns.iter().any(|c| c.eq_ignore_ascii_case(&old)) || (fk.parent_columns.is_empty() && t.primary_key.iter().any(|c| c.eq_ignore_ascii_case(&old))))) {
                                return Err(refuse(format!("renaming column `{old}`, which a foreign key of `{o}` refers to")));
                            }
                        }
                    }
                    let real = col_of(&defs[pos]).unwrap_or_else(|| old.clone());
                    let from = format!("`{}`", real.replace('`', "``"));
                    let to = format!("`{}`", new.replace('`', "``"));
                    for d in defs.iter_mut() {
                        if col_of(d).is_none() {
                            // The part before REFERENCES: the parent's columns are another table's.
                            let (own, rest) = match d.find(" REFERENCES ") {
                                Some(at) => d.split_at(at),
                                None => (d.as_str(), ""),
                            };
                            *d = format!("{}{rest}", own.replace(&from, &to));
                        }
                    }
                }
                defs[pos] = def;
                rebuild = true;
            }
            ("AUTO_INCREMENT", _) => {
                let v = w.iter().skip(1).find(|x| x.t != "=").and_then(|x| x.t.parse::<i64>().ok()).ok_or_else(|| refuse("AUTO_INCREMENT needs a number"))?;
                auto_increment = Some(v);
            }
            ("ENGINE", _) | ("DEFAULT", _) | ("CHARSET", _) | ("CHARACTER", _) | ("COLLATE", _) | ("CONVERT", _) | ("ROW_FORMAT", _) | ("COMMENT", _) => {
                // Through CREATE TABLE's check of the same options (ENGINE=InnoDB only, utf8 only).
                let probe = format!("CREATE TABLE x (a INT) {}", mysql::join(a));
                mysql::translate(mysql::tokens(&probe)?, &mysql::Ctx { db: None, user: "", conn_id: 0, last_id: 0, version: "", write: false })?;
            }
            ("ADD", _) => {
                // ADD [COLUMN] def [FIRST | AFTER x]: a column at the end, or rebuilt where asked.
                let i = if word(1) == "COLUMN" { 2 } else { 1 };
                let def = text_from(i);
                let up_def = def.to_ascii_uppercase();
                if up_def.contains(" AFTER ") {
                    return Err(refuse("ADD COLUMN ... AFTER (a column in the middle of a table)"));
                }
                if up_def.ends_with(" FIRST") {
                    return Err(refuse("ADD COLUMN ... FIRST"));
                }
                let probe = format!("CREATE TABLE x ({def})");
                let made = mysql::translate(mysql::tokens(&probe)?, &mysql::Ctx { db: None, user: "", conn_id: 0, last_id: 0, version: "", write: false })?;
                let inner = &made[0][made[0].find('(').expect("body") + 1..made[0].rfind(')').expect("body")];
                after.push(format!("ALTER TABLE {} ADD COLUMN {inner}", q(&t.name)));
            }
            ("DROP", _) => {
                let i = if word(1) == "COLUMN" { 2 } else { 1 };
                let col = w.get(i).map(|x| bare(&x.t)).ok_or_else(|| refuse("DROP needs a column"))?;
                after.push(format!("ALTER TABLE {} DROP COLUMN {}", q(&t.name), q(&col)));
            }
            ("RENAME", _) => {
                after.push(format!("ALTER TABLE {} {}", q(&t.name), mysql::join(a)));
            }
            (other, _) => return Err(refuse(format!("ALTER TABLE ... {other}"))),
        }
    }
    let mut out = Vec::new();
    if rebuild {
        if t.temp {
            return Err(refuse("rebuilding a TEMPORARY table"));
        }
        let has_triggers = db.query("SELECT count(*) FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE", &[crate::value::Value::Text(t.name.clone())]).map(|r| r.rows[0][0] != crate::value::Value::Integer(0)).unwrap_or(true);
        if has_triggers {
            return Err(refuse("rebuilding a table with triggers (drop them, ALTER, make them again)"));
        }
        let create = format!("CREATE TABLE `{}` ({})", t.name.replace('`', "``"), defs.join(", "));
        let made = mysql::translate(mysql::tokens(&create)?, &mysql::Ctx { db: None, user: "", conn_id: 0, last_id: 0, version: "", write: false })?;
        let tmp = format!("_phai_rebuild_{}", t.name);
        // The new table under a name of its own; its indexes after the rename (their names are
        // still the old table's until it is dropped).
        let first = &made[0];
        let body_at = first.find('(').expect("a body");
        out.push(format!("CREATE TABLE {} {}", q(&tmp), &first[body_at..]));
        out.push(format!("INSERT INTO {} SELECT * FROM {}", q(&tmp), q(&t.name)));
        out.push(format!("DROP TABLE {}", q(&t.name)));
        out.push(format!("ALTER TABLE {} RENAME TO {}", q(&tmp), q(&t.name)));
        out.extend(made.into_iter().skip(1));
    }
    out.extend(after);
    if let Some(n) = auto_increment {
        // The next id is n: the counter holds the last one given (a table with AUTO_INCREMENT
        // has a counter; one without ignores it, as MySQL does for an InnoDB table without one).
        if t.sql.to_ascii_uppercase().contains("AUTOINCREMENT") || defs.iter().any(|d| d.contains(" AUTO_INCREMENT")) {
            out.push(format!("INSERT INTO sqlite_sequence(name, seq) SELECT {lit}, 0 WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = {lit})", lit = mysql_lit(&t.name)));
            out.push(format!("UPDATE sqlite_sequence SET seq = max(seq, {}) WHERE name = {}", n - 1, mysql_lit(&t.name)));
        }
    }
    Ok(Some(out))
}

fn mysql_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(name: &str, setup: &str) -> Database {
        let dir = std::env::temp_dir().join("phai-sql-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(format!("{}-alter-{name}.phdb", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let db = Database::create(&p).unwrap();
        for st in setup.split(";
") {
            if !st.trim().is_empty() {
                db.execute(st, &[]).unwrap();
            }
        }
        db
    }

    /// Plans the ALTER and runs it as the server does (in one transaction).
    fn alter(db: &Database, sql: &str) -> Result<()> {
        let toks = mysql::split(mysql::tokens(sql)?).remove(0);
        let stmts = plan(db, &toks)?.expect("planned");
        db.execute("PRAGMA foreign_keys = OFF", &[])?;
        db.execute("BEGIN", &[])?;
        for s in &stmts {
            if let Err(e) = db.execute(s, &[]) {
                db.execute("ROLLBACK", &[])?;
                return Err(e);
            }
        }
        db.execute("COMMIT", &[]).map(|_| ())
    }

    fn sql_of(db: &Database, t: &str) -> String {
        match &db.query(&format!("SELECT sql FROM sqlite_schema WHERE name = '{t}'"), &[]).unwrap().rows[0][0] {
            crate::value::Value::Text(s) => s.clone(),
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn a_duplicate_key_changes_nothing() {
        let d = db("dup", "CREATE TABLE t(id INT NOT NULL, n TEXT);
INSERT INTO t VALUES (1, 'a'), (1, 'b')");
        let before = sql_of(&d, "t");
        assert!(alter(&d, "ALTER TABLE `t` ADD PRIMARY KEY (`id`)").is_err());
        assert_eq!(sql_of(&d, "t"), before);
        assert_eq!(d.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0], crate::value::Value::Integer(2));
    }

    #[test]
    fn change_and_foreign_keys() {
        let d = db("change", "CREATE TABLE p(id INTEGER PRIMARY KEY);
CREATE TABLE c(id INT, pid INT);
INSERT INTO p VALUES (1);
INSERT INTO c VALUES (10, 1)");
        alter(&d, "ALTER TABLE `c` ADD CONSTRAINT `fk1` FOREIGN KEY (`pid`) REFERENCES `p` (`id`)").unwrap();
        assert!(sql_of(&d, "c").contains("REFERENCES"), "{}", sql_of(&d, "c"));
        alter(&d, "ALTER TABLE `c` CHANGE `pid` `parent` int NOT NULL").unwrap();
        assert_eq!(d.query("SELECT parent FROM c", &[]).unwrap().rows[0][0], crate::value::Value::Integer(1));
        assert!(sql_of(&d, "c").contains(r#"CONSTRAINT "fk1" FOREIGN KEY ("parent")"#), "{}", sql_of(&d, "c"));
        let toks = mysql::split(mysql::tokens("ALTER TABLE `p` CHANGE `id` `pid` int NOT NULL").unwrap()).remove(0);
        assert!(matches!(plan(&d, &toks), Err(Error::Unsupported(_))));
        alter(&d, "ALTER TABLE `c` DROP FOREIGN KEY `fk1`").unwrap();
        assert!(!sql_of(&d, "c").contains("REFERENCES"), "{}", sql_of(&d, "c"));
        assert_eq!(d.query("PRAGMA integrity_check", &[]).unwrap().rows[0][0], crate::value::Value::Text("ok".into()));
    }

    #[test]
    fn what_is_refused() {
        let d = db("refuse", "CREATE TABLE t(a INT, b INT);
CREATE TABLE g(a INT);
CREATE TRIGGER tr AFTER INSERT ON g BEGIN SELECT 1; END");
        for bad in ["ALTER TABLE `t` ADD COLUMN `c` INT AFTER `a`", "ALTER TABLE `t` ADD COLUMN `c` INT FIRST", "ALTER TABLE `g` ADD PRIMARY KEY (`a`)"] {
            let toks = mysql::split(mysql::tokens(bad).unwrap()).remove(0);
            assert!(matches!(plan(&d, &toks), Err(Error::Unsupported(_))), "{bad}");
        }
    }
}
