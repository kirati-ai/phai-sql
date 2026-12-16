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

/// One token of SQLite's text, rendered for MySQL, with the space before it.
struct Piece {
    gap: String,
    text: String,
    /// What it is, for finding `||`'s operands: an operator's text, or "" for an operand.
    op: String,
}

/// SQLite's text of an expression as MySQL's: names in backticks, strings in MySQL's escapes,
/// `a || b` as `CONCAT(a, b)` (MySQL's `||` is OR; both give NULL when either side is NULL), the
/// rest as written (spaces kept).
pub(crate) fn expr_text(sql: &str) -> Result<String> {
    let toks = tokenize(sql)?;
    let mut p: Vec<Piece> = Vec::new();
    let mut at = 0;
    for t in toks.iter().filter(|t| t.k != K::End) {
        let text = match &t.k {
            K::Quoted => bq(&t.text),
            K::Str => string(&t.text),
            K::Blob(b) => format!("x'{}'", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
            _ => sql[t.start..t.end].to_string(),
        };
        let op = if t.k == K::Op { t.text.clone() } else { String::new() };
        p.push(Piece { gap: sql[at..t.start].to_string(), text, op });
        at = t.end;
    }
    // The server's phai_text(x) and phai_decimal(x, s) around CONCAT's arguments (mysql.rs,
    // mysql/decimals.rs) go: MySQL's own CONCAT takes x. Their parentheses go too where x is one
    // primary (a name, `t.c`, a call, a group).
    let mut k = 0;
    while k + 1 < p.len() {
        let decimal = p[k].text.eq_ignore_ascii_case("phai_decimal");
        if !(p[k].op.is_empty() && (decimal || p[k].text.eq_ignore_ascii_case("phai_text")) && p[k + 1].op == "(") {
            k += 1;
            continue;
        }
        let mut c = k + 1;
        let mut depth = 0;
        loop {
            if p[c].op == "(" {
                depth += 1;
            } else if p[c].op == ")" {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            c += 1;
            if c >= p.len() {
                return Err(Error::Unsupported(format!("phai_text( in {sql} is not closed")));
            }
        }
        // phai_decimal's `, s` goes first.
        if decimal {
            let mut d = 0;
            let comma = (k + 2..c).rev().find(|&j| {
                if p[j].op == ")" {
                    d += 1;
                } else if p[j].op == "(" {
                    d -= 1;
                }
                d == 0 && p[j].op == ","
            });
            if let Some(comma) = comma {
                p.drain(comma..c);
                c = comma;
            }
        }
        let inner = &p[k + 2..c];
        let primary = inner.len() == 1
            || (inner.len() == 3 && inner[0].op.is_empty() && inner[1].op == "." && inner[2].op.is_empty())
            || (inner.len() >= 3 && inner[0].op.is_empty() && inner[1].op == "(" && {
                let mut d = 0;
                inner[1..].iter().position(|x| {
                    if x.op == "(" {
                        d += 1;
                    } else if x.op == ")" {
                        d -= 1;
                    }
                    d == 0
                }) == Some(inner.len() - 2)
            });
        let gap = p[k].gap.clone();
        if primary {
            p.remove(c);
            p.remove(k + 1);
            p.remove(k);
        } else {
            p.remove(k);
        }
        p[k].gap = gap;
    }
    // The server's CASTs (mysql.rs) as they were written: phai_signed(x, how, unsigned) is
    // CAST(x AS SIGNED / UNSIGNED), phai_store_decimal(x, p, s, '', 1) CAST(x AS DECIMAL(p,s)).
    let mut k = 0;
    while k + 1 < p.len() {
        let name = p[k].text.to_ascii_lowercase();
        // phai_mod(a, b) is MOD(a, b).
        if name == "phai_mod" && p.get(k + 1).is_some_and(|x| x.op == "(") {
            p[k].text = "MOD".into();
        }
        let signed = name == "phai_signed";
        if !(p[k].op.is_empty() && (signed || name == "phai_store_decimal") && p[k + 1].op == "(") {
            k += 1;
            continue;
        }
        let mut depth = 0;
        let mut commas = Vec::new();
        let mut c = k + 1;
        loop {
            if p[c].op == "(" {
                depth += 1;
            } else if p[c].op == ")" {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if depth == 1 && p[c].op == "," {
                commas.push(c);
            }
            c += 1;
            if c >= p.len() {
                return Err(Error::Unsupported(format!("{name}( in {sql} is not closed")));
            }
        }
        let arg = |a: usize, b: usize| p[a + 1..b].iter().map(|x| x.text.as_str()).collect::<String>();
        let l = commas.len();
        let tail = if signed && l >= 2 {
            Some((commas[l - 2], if arg(commas[l - 1], c) == "1" { "UNSIGNED".to_string() } else { "SIGNED".to_string() }))
        } else if !signed && l >= 4 && arg(commas[l - 2], commas[l - 1]) == "''" {
            Some((commas[l - 4], format!("DECIMAL({},{})", arg(commas[l - 4], commas[l - 3]), arg(commas[l - 3], commas[l - 2]))))
        } else {
            None
        };
        if let Some((from, ty)) = tail {
            p.splice(from..c, [Piece { gap: " ".into(), text: "AS".into(), op: String::new() }, Piece { gap: " ".into(), text: ty, op: String::new() }]);
            p[k].text = "CAST".into();
        }
        k += 1;
    }
    // `||`, from the first: its operands are the primaries beside it (it binds tighter than any
    // other binary operator).
    while let Some(i) = p.iter().position(|x| x.op == "||") {
        let fail = || Error::Unsupported(format!("|| in {sql}: its operands can't be found to write CONCAT"));
        // Left: a parenthesized group (and the function before it), or a name (qualified), or a
        // literal.
        let mut ls = i.checked_sub(1).ok_or_else(fail)?;
        if p[ls].op == ")" {
            let mut depth = 0;
            loop {
                if p[ls].op == ")" {
                    depth += 1;
                } else if p[ls].op == "(" {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                ls = ls.checked_sub(1).ok_or_else(fail)?;
            }
            if ls > 0 && p[ls - 1].op.is_empty() {
                ls -= 1;
            }
        } else if !p[ls].op.is_empty() {
            return Err(fail());
        }
        while ls >= 2 && p[ls - 1].op == "." && p[ls - 2].op.is_empty() {
            ls -= 2;
        }
        // Right: the same, forward.
        let mut re = i + 1;
        if re >= p.len() {
            return Err(fail());
        }
        if p[re].op == "-" || p[re].op == "+" {
            re += 1;
        }
        if re >= p.len() {
            return Err(fail());
        }
        if p[re].op.is_empty() {
            while re + 2 < p.len() && p[re + 1].op == "." && p[re + 2].op.is_empty() {
                re += 2;
            }
            if re + 1 < p.len() && p[re + 1].op == "(" {
                re += 1;
            }
        }
        if p[re].op == "(" {
            let mut depth = 0;
            loop {
                if p[re].op == "(" {
                    depth += 1;
                } else if p[re].op == ")" {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                re += 1;
                if re >= p.len() {
                    return Err(fail());
                }
            }
        } else if !p[re].op.is_empty() {
            return Err(fail());
        }
        let render = |r: &[Piece]| r.iter().enumerate().map(|(k, x)| if k == 0 { x.text.clone() } else { format!("{}{}", x.gap, x.text) }).collect::<String>();
        let merged = Piece { gap: p[ls].gap.clone(), text: format!("CONCAT({}, {})", render(&p[ls..i]), render(&p[i + 1..=re]).trim_start()), op: String::new() };
        p.splice(ls..=re, [merged]);
    }
    let mut out: String = p.iter().map(|x| format!("{}{}", x.gap, x.text)).collect();
    out.push_str(&sql[at..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_text_as_mysql() {
        assert_eq!(expr_text(r#""a" || 'x''y' || f("b", 2) || t.c"#).unwrap(), "CONCAT(CONCAT(CONCAT(`a`, 'x''y'), f(`b`, 2)), t.c)");
        assert_eq!(expr_text("UPDATE \"i\" SET n = ((('m ')) || ((NEW.\"q\"))) WHERE id = 1").unwrap(), "UPDATE `i` SET n = (CONCAT((('m ')), ((NEW.`q`)))) WHERE id = 1");
        assert_eq!(expr_text(r"'a\b'").unwrap(), r"'a\\b'");
        // The server's wrappers around CONCAT's arguments go again (a view made through it).
        assert_eq!(
            expr_text("(phai_text(a) || 'x' || phai_decimal(t.amt,2) || phai_text(a + 1) || phai_text(f(b, 2)))").unwrap(),
            "(CONCAT(CONCAT(CONCAT(CONCAT(a, 'x'), t.amt), (a + 1)), f(b, 2)))"
        );
        // And its CASTs.
        assert_eq!(expr_text("phai_signed(a * 2,3,0) + phai_signed(phai_signed(b,1,0),1,1) - phai_store_decimal(c,10,2,'',1)").unwrap(), "CAST(a * 2 AS SIGNED) + CAST(CAST(b AS SIGNED) AS UNSIGNED) - CAST(c AS DECIMAL(10,2))");
        assert_eq!(expr_text("phai_mod(a , 2) + 1").unwrap(), "MOD(a , 2) + 1");
        // A column's own phai_store_decimal (not a CAST's) is left.
        assert_eq!(expr_text("phai_store_decimal(c,10,2,'amt',0)").unwrap(), "phai_store_decimal(c,10,2,'amt',0)");
    }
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

/// A trigger in MySQL's form: (name, event, table, timing, its CREATE TRIGGER). What MySQL's
/// triggers can't say is refused: WHEN, UPDATE OF columns, INSTEAD OF.
pub(crate) fn mysql_trigger(sql: &str) -> Result<(String, String, String, String, String)> {
    use crate::sql::ast::{Piece, Timing, TriggerEvent};
    let def = crate::sql::parser::trigger_def(sql)?;
    let refuse = |what: &str| Error::Unsupported(format!("the trigger {} in MySQL's form: {what}", def.name));
    if def.when.is_some() {
        return Err(refuse("WHEN (MySQL's triggers have none)"));
    }
    let timing = match def.timing {
        Timing::Before => "BEFORE",
        Timing::After => "AFTER",
        Timing::InsteadOf => return Err(refuse("INSTEAD OF")),
    };
    let event = match &def.event {
        TriggerEvent::Insert => "INSERT",
        TriggerEvent::Delete => "DELETE",
        TriggerEvent::Update(cols) if cols.is_empty() => "UPDATE",
        TriggerEvent::Update(_) => return Err(refuse("UPDATE OF columns")),
    };
    let mut body = Vec::new();
    for st in &def.body {
        let mut text = String::new();
        for p in st {
            match p {
                Piece::Text(t) => text.push_str(t),
                Piece::Ref { new, col } => text.push_str(&format!("{}.\"{}\"", if *new { "NEW" } else { "OLD" }, col.replace('"', "\"\""))),
            }
        }
        body.push(format!("  {};", expr_text(text.trim())?));
    }
    // `ON main.t` as written in the file: the table's name alone (the database is the one shown).
    let table = crate::sql::ast::split_qualified(&def.table).map_or(def.table.as_str(), |(_, n)| n).to_string();
    let create = format!("CREATE DEFINER=`root`@`%` TRIGGER {} {timing} {event} ON {} FOR EACH ROW BEGIN\n{}\nEND", bq(&def.name), bq(&table), body.join("\n"));
    Ok((def.name.clone(), event.to_string(), table, timing.to_string(), create))
}

/// A view's CREATE VIEW in MySQL's form (SHOW CREATE TABLE / VIEW of a view): its SELECT with
/// names in backticks and MySQL's strings.
pub(crate) fn mysql_view(v: &crate::schema::View) -> Result<String> {
    let toks = tokenize(&v.sql)?;
    let at = toks.iter().position(|t| t.k == K::Word && t.text.eq_ignore_ascii_case("AS")).ok_or_else(|| Error::Sql(format!("the view {}", v.name)))?;
    let body = &v.sql[toks[at].end..];
    Ok(format!("CREATE ALGORITHM=UNDEFINED DEFINER=`root`@`%` SQL SECURITY DEFINER VIEW {} AS {}", bq(&v.name), expr_text(body.trim())?))
}

/// A column's type in MySQL's form, as SHOW CREATE TABLE, SHOW COLUMNS and information_schema
/// all give it: an ENUM made by the server from its CHECK of the values, `int` for the INTEGER
/// rowid column (made from `int ... AUTO_INCREMENT`), `longblob` for no type at all.
pub(crate) fn column_type(t: &Table, i: usize, checks: &[(String, Option<String>)]) -> Result<String> {
    let c = &t.columns[i];
    let enum_check = checks.iter().find(|(_, name)| name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&format!("phai_enum_{}", c.name))));
    Ok(if let Some((expr, _)) = enum_check {
        let up = expr.to_ascii_uppercase();
        let at = up.find(" IN ").ok_or_else(|| Error::Sql(format!("the ENUM of {}", c.name)))?;
        let list = expr[at + 4..].trim();
        format!("enum{}", expr_text(list)?)
    } else if Some(i) == t.rowid_alias && c.decl_type.eq_ignore_ascii_case("INTEGER") {
        "int".to_string()
    } else if c.decl_type.trim().is_empty() {
        "longblob".to_string()
    } else {
        // The ON UPDATE CURRENT_TIMESTAMP mark is not part of MySQL's type (mysql/updates.rs).
        c.decl_type.to_ascii_lowercase().replace(&format!(" {}", super::mysql::ON_UPDATE_MARK), "")
    })
}

/// Whether column `c` is ON UPDATE CURRENT_TIMESTAMP (its declared type carries the mark).
pub(crate) fn on_update(c: &crate::schema::Column) -> bool {
    c.decl_type.to_ascii_lowercase().split(|ch: char| ch.is_whitespace() || ch == '(').any(|w| w == super::mysql::ON_UPDATE_MARK)
}

/// The table's CREATE TABLE in MySQL's form.
pub(crate) fn mysql_create(db: &Database, t: &Table) -> Result<String> {
    let toks = tokenize(&t.sql)?;
    let checks = crate::sql::dml::checks_named(&t.sql);
    let auto = t.sql.to_ascii_uppercase().contains("AUTOINCREMENT");
    let mut lines = Vec::new();
    for (i, c) in t.columns.iter().enumerate() {
        let mut s = format!("  {} ", bq(&c.name));
        let ty = column_type(t, i, &checks)?;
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
        if on_update(c) {
            s.push_str(" ON UPDATE CURRENT_TIMESTAMP");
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
        lines.push(format!("  {}KEY {} ({})", if unique { "UNIQUE " } else { "" }, bq(&super::mysql::key_name(&t.name, &ix.name)), list.join(",")));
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
            bq(&fk.name.clone().unwrap_or_else(|| format!("{}_ibfk_{}", t.name, n + 1))),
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
