//! SHOW CREATE TABLE in MySQL's own form, made from the table's schema, so that mysqldump's
//! output (and a client that reads it) can be fed back through the server and give the same
//! table. The CREATE TABLE phai-sql keeps is SQLite's text; given back through MySQL's dialect
//! its double-quoted names would become strings, so it can't be shown as it is.
//!
//! The type CHECKs the server added (`phai_len_`, `phai_int_`, `phai_date_`) aren't shown: the
//! type says them, and the CREATE TABLE they go back through adds them again. An ENUM's CHECK
//! (`phai_enum_`) is shown as the ENUM. What MySQL can't hold is refused, naming it: an index on
//! an expression, a partial index.

use crate::database::Database;
use crate::error::{Error, Result};
use crate::schema::{FkAction, Table};
use crate::sql::lexer::{tokenize, Token, K};

fn bq(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// A string as MySQL reads one: `'` doubled, `\` doubled (MySQL's strings take backslash
/// escapes).
fn string(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

/// SQLite's text of an expression as MySQL's: names in backticks, strings in MySQL's escapes,
/// the rest as written (spaces kept).
pub(crate) fn expr_text(sql: &str) -> Result<String> {
    let toks = tokenize(sql)?;
    let mut out = String::new();
    let mut at = 0;
    for t in toks.iter().filter(|t| t.k != K::End) {
        out.push_str(&sql[at..t.start]);
        match &t.k {
            K::Quoted => out.push_str(&bq(&t.text)),
            K::Str => out.push_str(&string(&t.text)),
            K::Blob(b) => out.push_str(&format!("x'{}'", b.iter().map(|x| format!("{x:02x}")).collect::<String>())),
            _ => out.push_str(&sql[t.start..t.end]),
        }
        at = t.end;
    }
    Ok(out)
}

/// The column definitions of a CREATE TABLE text: each one's tokens, at the top level.
fn defs(toks: &[Token]) -> Vec<&[Token]> {
    let Some(open) = toks.iter().position(|t| t.k == K::Op && t.text == "(") else { return Vec::new() };
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = open + 1;
    for (i, t) in toks.iter().enumerate().skip(open) {
        if t.k == K::Op && t.text == "(" {
            depth += 1;
        } else if t.k == K::Op && t.text == ")" {
            depth -= 1;
            if depth == 0 {
                out.push(&toks[start..i]);
                break;
            }
        } else if depth == 1 && t.k == K::Op && t.text == "," {
            out.push(&toks[start..i]);
            start = i + 1;
        }
    }
    out
}

/// A column's DEFAULT as written in the CREATE TABLE, if it has one.
fn default_text(sql: &str, toks: &[Token], col: &str) -> Option<String> {
    for d in defs(toks) {
        let Some(first) = d.first() else { continue };
        if !matches!(first.k, K::Word | K::Quoted | K::Str) || !first.text.eq_ignore_ascii_case(col) {
            continue;
        }
        let i = d.iter().position(|t| t.k == K::Word && t.text.eq_ignore_ascii_case("DEFAULT"))?;
        let v = d.get(i + 1)?;
        let end = if v.k == K::Op && v.text == "(" {
            let mut depth = 0;
            let mut j = i + 1;
            while j < d.len() {
                if d[j].k == K::Op && d[j].text == "(" {
                    depth += 1;
                } else if d[j].k == K::Op && d[j].text == ")" {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            d.get(j)?.end
        } else if v.k == K::Op && (v.text == "-" || v.text == "+") {
            d.get(i + 2)?.end
        } else {
            v.end
        };
        return Some(sql[v.start..end].to_string());
    }
    None
}

fn action(a: FkAction) -> &'static str {
    match a {
        FkAction::NoAction => "NO ACTION",
        FkAction::Restrict => "RESTRICT",
        FkAction::SetNull => "SET NULL",
        FkAction::SetDefault => "SET DEFAULT",
        FkAction::Cascade => "CASCADE",
    }
}

/// A view's CREATE VIEW in MySQL's form (SHOW CREATE TABLE / VIEW of a view): its SELECT with
/// names in backticks and MySQL's strings.
pub(crate) fn mysql_view(v: &crate::schema::View) -> Result<String> {
    let toks = tokenize(&v.sql)?;
    let at = toks.iter().position(|t| t.k == K::Word && t.text.eq_ignore_ascii_case("AS")).ok_or_else(|| Error::Sql(format!("the view {}", v.name)))?;
    let body = &v.sql[toks[at].end..];
    Ok(format!("CREATE ALGORITHM=UNDEFINED DEFINER=`root`@`%` SQL SECURITY DEFINER VIEW {} AS {}", bq(&v.name), expr_text(body.trim())?))
}

/// The table's CREATE TABLE in MySQL's form.
pub(crate) fn mysql_create(db: &Database, t: &Table) -> Result<String> {
    let toks = tokenize(&t.sql)?;
    let checks = crate::sql::dml::checks_named(&t.sql);
    let auto = t.sql.to_ascii_uppercase().contains("AUTOINCREMENT");
    let mut lines = Vec::new();
    for (i, c) in t.columns.iter().enumerate() {
        let mut s = format!("  {} ", bq(&c.name));
        // An ENUM made by the server: its CHECK of the values, given back as the type.
        let enum_check = checks.iter().find(|(_, name)| name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&format!("phai_enum_{}", c.name))));
        let ty = if let Some((expr, _)) = enum_check {
            let up = expr.to_ascii_uppercase();
            let at = up.find(" IN ").ok_or_else(|| Error::Sql(format!("the ENUM of {}", c.name)))?;
            let list = expr[at + 4..].trim();
            format!("enum{}", expr_text(list)?)
        } else if Some(i) == t.rowid_alias && c.decl_type.eq_ignore_ascii_case("INTEGER") {
            "int".to_string()
        } else if c.decl_type.trim().is_empty() {
            "longblob".to_string()
        } else {
            c.decl_type.to_ascii_lowercase()
        };
        s.push_str(&ty);
        if let (Some(g), Some(e)) = (c.generated, c.generated_expr.as_deref()) {
            s.push_str(&format!(" GENERATED ALWAYS AS ({}) {}", expr_text(e)?, if g == crate::schema::Generated::Stored { "STORED" } else { "VIRTUAL" }));
        }
        let pk = Some(i) == t.rowid_alias || t.primary_key.iter().any(|p| p.eq_ignore_ascii_case(&c.name));
        if c.not_null || pk {
            s.push_str(" NOT NULL");
        }
        match default_text(&t.sql, &toks, &c.name) {
            Some(d) => s.push_str(&format!(" DEFAULT {}", expr_text(&d)?)),
            None if !c.not_null && !pk && c.generated.is_none() => s.push_str(" DEFAULT NULL"),
            None => {}
        }
        if Some(i) == t.rowid_alias && auto {
            s.push_str(" AUTO_INCREMENT");
        }
        lines.push(s);
    }
    let pk: Vec<String> = match t.rowid_alias {
        Some(a) => vec![t.columns[a].name.clone()],
        None => t.primary_key.clone(),
    };
    if !pk.is_empty() {
        lines.push(format!("  PRIMARY KEY ({})", pk.iter().map(|c| bq(c)).collect::<Vec<_>>().join(",")));
    }
    let mut used = std::collections::HashSet::new();
    for u in &t.uniques {
        if u.iter().map(|c| c.to_ascii_lowercase()).eq(pk.iter().map(|c| c.to_ascii_lowercase())) {
            continue;
        }
        let mut name = u[0].clone();
        let mut n = 2;
        while !used.insert(name.to_ascii_lowercase()) {
            name = format!("{}_{n}", u[0]);
            n += 1;
        }
        lines.push(format!("  UNIQUE KEY {} ({})", bq(&name), u.iter().map(|c| bq(c)).collect::<Vec<_>>().join(",")));
    }
    for ix in db.indexes().iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name) && i.sql.is_some()) {
        if ix.partial {
            return Err(Error::Unsupported(format!("SHOW CREATE TABLE {}: the index {} is partial (WHERE), which MySQL can't hold", t.name, ix.name)));
        }
        let Some(cols) = &ix.columns else {
            return Err(Error::Unsupported(format!("SHOW CREATE TABLE {}: the index {} is on an expression", t.name, ix.name)));
        };
        let unique = ix.sql.as_deref().is_some_and(|s| s.to_ascii_uppercase().starts_with("CREATE UNIQUE"));
        let list: Vec<String> = cols.iter().map(|c| format!("{}{}", bq(&c.name), if c.desc { " DESC" } else { "" })).collect();
        lines.push(format!("  {}KEY {} ({})", if unique { "UNIQUE " } else { "" }, bq(&ix.name), list.join(",")));
    }
    for (expr, name) in &checks {
        match name {
            Some(n) if n.to_ascii_lowercase().starts_with("phai_") => {}
            Some(n) => lines.push(format!("  CONSTRAINT {} CHECK ({})", bq(n), expr_text(expr)?)),
            None => lines.push(format!("  CHECK ({})", expr_text(expr)?)),
        }
    }
    for (n, fk) in t.foreign_keys.iter().enumerate() {
        let to: Vec<String> = if fk.parent_columns.is_empty() { db.table(&fk.parent).map(|p| if p.primary_key.is_empty() { p.rowid_alias.map(|a| vec![p.columns[a].name.clone()]).unwrap_or_default() } else { p.primary_key.clone() }).unwrap_or_default() } else { fk.parent_columns.clone() };
        let mut s = format!(
            "  CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
            bq(&format!("{}_ibfk_{}", t.name, n + 1)),
            fk.columns.iter().map(|c| bq(c)).collect::<Vec<_>>().join(","),
            bq(&fk.parent),
            to.iter().map(|c| bq(c)).collect::<Vec<_>>().join(",")
        );
        if fk.on_delete != FkAction::NoAction {
            s.push_str(&format!(" ON DELETE {}", action(fk.on_delete)));
        }
        if fk.on_update != FkAction::NoAction {
            s.push_str(&format!(" ON UPDATE {}", action(fk.on_update)));
        }
        lines.push(s);
    }
    Ok(format!("CREATE TABLE {} (\n{}\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin", bq(&t.name), lines.join(",\n")))
}
