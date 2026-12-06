//! Where each column of a result comes from, for MySQL's column definitions: the table (as the
//! query names it, and its real name), the column's own name, and MySQL's flags for it (NOT
//! NULL, PRIMARY KEY, UNIQUE, part of an index, AUTO_INCREMENT). Clients use them: phpMyAdmin
//! edits and deletes rows of a result only when a column of it is a unique key.
//!
//! Worked out from phai-sql's parse of the SELECT: a bare column or `*` of a table in FROM has
//! an origin; an expression, a subquery's column or anything in a compound has none (MySQL gives
//! those none either). When the count doesn't come out as the result's, nothing is given.

use crate::database::Database;
use crate::sql::ast::{Core, Expr, ResultCol, Select, Source, Stmt};

pub(crate) const NOT_NULL: u16 = 1;
pub(crate) const PRI_KEY: u16 = 2;
pub(crate) const UNIQUE_KEY: u16 = 4;
pub(crate) const MULTIPLE_KEY: u16 = 8;
pub(crate) const AUTO_INCREMENT: u16 = 512;

#[derive(Clone, Debug)]
pub(crate) struct Origin {
    /// The table as the query names it (its alias).
    pub(crate) table: String,
    pub(crate) org_table: String,
    pub(crate) org_name: String,
    pub(crate) flags: u16,
    /// The column's DECIMAL(p,s) as declared (precision, scale): MySQL sends such a column as
    /// DECIMAL with s digits after the point, every row alike.
    pub(crate) decimal: Option<(u32, u8)>,
}

/// A declared type's DECIMAL(p,s): `decimal(15,5)`, `DEC(10)`, `numeric(12,2)`, `fixed(8,3)`,
/// and DECIMAL alone, MySQL's (10,0). A bare NUMERIC is SQLite's (any number), not this.
pub(crate) fn decimal_of(decl: &str) -> Option<(u32, u8)> {
    let d = decl.trim().to_ascii_lowercase();
    let word: String = d.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if !matches!(word.as_str(), "decimal" | "dec" | "numeric" | "fixed") {
        return None;
    }
    let rest = d[word.len()..].trim_start();
    let Some(inner) = rest.strip_prefix('(').and_then(|r| r.split(')').next()) else {
        return (word != "numeric").then_some((10, 0));
    };
    let mut parts = inner.split(',').map(|x| x.trim().parse::<u32>());
    let p = parts.next()?.ok()?;
    let s = match parts.next() {
        Some(s) => s.ok()?,
        None => 0,
    };
    (parts.next().is_none() && (1..=65).contains(&p) && s <= 30 && s <= p).then_some((p, s as u8))
}

fn origin(db: &Database, alias: &str, table: &str, col: &str) -> Option<Origin> {
    let t = db.table(table)?;
    let (i, c) = t.columns.iter().enumerate().find(|(_, c)| c.name.eq_ignore_ascii_case(col))?;
    let mut flags = 0;
    let pk = Some(i) == t.rowid_alias || t.primary_key.iter().any(|p| p.eq_ignore_ascii_case(&c.name));
    if c.not_null || pk {
        flags |= NOT_NULL;
    }
    if pk {
        flags |= PRI_KEY;
    }
    if Some(i) == t.rowid_alias && t.sql.to_ascii_uppercase().contains("AUTOINCREMENT") {
        flags |= AUTO_INCREMENT;
    }
    // A single-column UNIQUE constraint or index makes it a unique key; any index it starts
    // makes it MULTIPLE_KEY, as MySQL marks them.
    if t.uniques.iter().any(|u| u.len() == 1 && u[0].eq_ignore_ascii_case(&c.name)) {
        flags |= UNIQUE_KEY;
    }
    for ix in db.indexes().iter().filter(|x| x.table.eq_ignore_ascii_case(&t.name)) {
        let Some(cols) = &ix.columns else { continue };
        let unique = ix.sql.as_deref().is_none_or(|s| s.to_ascii_uppercase().starts_with("CREATE UNIQUE"));
        if cols.first().is_some_and(|x| x.name.eq_ignore_ascii_case(&c.name)) {
            if unique && cols.len() == 1 && !ix.partial {
                flags |= UNIQUE_KEY;
            } else {
                flags |= MULTIPLE_KEY;
            }
        }
    }
    Some(Origin { table: alias.to_string(), org_table: t.name.clone(), org_name: c.name.clone(), flags, decimal: decimal_of(&c.decl_type) })
}

/// The origin of each result column of `sql`, if it can be told.
pub(crate) fn origins(db: &Database, sql: &str, count: usize) -> Option<Vec<Option<Origin>>> {
    let Ok(Stmt::Select(sel)) = crate::sql::parser::parse(sql) else { return None };
    let Select { with, first, rest, .. } = &sel;
    if !with.is_empty() || !rest.is_empty() {
        return None;
    }
    let Core::Select { cols, from, .. } = first else { return None };
    // The tables of FROM: (alias, real name), or None for a source that isn't a table.
    let mut sources: Vec<Option<(String, String)>> = Vec::new();
    if let Some(f) = from {
        for s in std::iter::once(&f.first).chain(f.joins.iter().map(|j| &j.src)) {
            sources.push(match s {
                Source::Table { name, alias, .. } if db.table(name).is_some() => Some((alias.clone().unwrap_or_else(|| name.clone()), name.clone())),
                _ => None,
            });
        }
        if f.joins.iter().any(|j| j.natural || !j.using.is_empty()) {
            return None;
        }
    }
    let mut out = Vec::new();
    for c in cols {
        match c {
            ResultCol::Star | ResultCol::TableStar(_) => {
                for s in &sources {
                    let Some((alias, real)) = s else { return None };
                    if let ResultCol::TableStar(q) = c {
                        if !q.eq_ignore_ascii_case(alias) {
                            continue;
                        }
                    }
                    let t = db.table(real)?;
                    for col in &t.columns {
                        out.push(origin(db, alias, real, &col.name));
                    }
                }
            }
            ResultCol::Expr(Expr::Col { table, name, .. }, ..) => {
                let found = sources.iter().flatten().find(|(alias, real)| match table {
                    Some(q) => q.eq_ignore_ascii_case(alias) || q.eq_ignore_ascii_case(real),
                    None => db.table(real).is_some_and(|t| t.columns.iter().any(|x| x.name.eq_ignore_ascii_case(name))),
                });
                out.push(found.and_then(|(alias, real)| origin(db, alias, real, name)));
            }
            ResultCol::Expr(..) => out.push(None),
        }
    }
    (out.len() == count).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::decimal_of;

    #[test]
    fn declared_decimals() {
        assert_eq!(decimal_of("decimal(15,5)"), Some((15, 5)));
        assert_eq!(decimal_of("DECIMAL( 5 , 2 ) NOT NULL"), Some((5, 2)));
        assert_eq!(decimal_of("dec(10)"), Some((10, 0)));
        assert_eq!(decimal_of("decimal"), Some((10, 0)));
        assert_eq!(decimal_of("numeric(12,2)"), Some((12, 2)));
        assert_eq!(decimal_of("fixed(8,3)"), Some((8, 3)));
        // SQLite's NUMERIC alone holds any number: not a DECIMAL.
        for not in ["numeric", "NUMERIC", "decimalx(5,2)", "int", "double", "decimal(5,6)", "decimal(66,2)", "decimal(5,2,1)", "decimal(a,b)", ""] {
            assert_eq!(decimal_of(not), None, "{not}");
        }
    }
}
