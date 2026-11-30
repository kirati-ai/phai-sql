//! The checks SQLite makes of a new table, an index or a view as it reads their CREATE
//! statement (build.c: sqlite3AddColumn, sqlite3AddDefaultValue, sqlite3AddPrimaryKey,
//! sqlite3AddCollateType, sqlite3AddGenerated, sqlite3CreateForeignKey, sqlite3CreateIndex,
//! sqlite3EndTable; resolve.c for CHECK, generated columns and index expressions), each refused
//! with SQLite's message, in the order SQLite meets them.

use super::ast::*;
use super::convert::Coll;
use crate::database::Database;
use crate::error::{Error, Result};

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

/// SQLite's standard type names (sqlite3StdType): a STRICT table's columns must have one.
const STD_TYPES: &[&str] = &["ANY", "BLOB", "INT", "INTEGER", "REAL", "TEXT"];

/// Functions SQLite doesn't mark SQLITE_FUNC_CONSTANT: refused in generated columns and index
/// expressions (allowed in CHECK).
const NON_DETERMINISTIC: &[&str] = &["random", "randomblob", "changes", "total_changes", "last_insert_rowid"];

/// Where an expression is, for resolve.c's "... prohibited in ..." messages.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ctx {
    Check,
    Generated,
    IndexExpr,
    PartialWhere,
}

impl Ctx {
    fn name(self) -> &'static str {
        match self {
            Ctx::Check => "CHECK constraints",
            Ctx::Generated => "generated columns",
            Ctx::IndexExpr => "index expressions",
            Ctx::PartialWhere => "partial index WHERE clauses",
        }
    }
}

/// Each node of `e`, outer first, not looking into subqueries.
pub(crate) fn walk<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr) -> Result<()>) -> Result<()> {
    f(e)?;
    let mut each = |x: &'e Expr| walk(x, f);
    match e {
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => each(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => {
            each(a)?;
            each(b)
        }
        Expr::Between { e, lo, hi, .. } => {
            each(e)?;
            each(lo)?;
            each(hi)
        }
        Expr::InList { e, list, .. } => {
            each(e)?;
            list.iter().try_for_each(each)
        }
        Expr::InSelect { e, .. } => each(e),
        Expr::Like { e, pat, esc, .. } => {
            each(e)?;
            each(pat)?;
            esc.as_deref().map_or(Ok(()), each)
        }
        Expr::Case { base, whens, otherwise } => {
            base.as_deref().map_or(Ok(()), &mut each)?;
            for (a, b) in whens {
                each(a)?;
                each(b)?;
            }
            otherwise.as_deref().map_or(Ok(()), each)
        }
        Expr::Func { args, .. } | Expr::Row(args) => args.iter().try_for_each(each),
        Expr::Window { func, filter, .. } => {
            each(func)?;
            filter.as_deref().map_or(Ok(()), each)
        }
        _ => Ok(()),
    }
}

/// What resolve.c refuses in an expression of a table's definition or an index.
pub(crate) fn prohibited(e: &Expr, ctx: Ctx) -> Result<()> {
    walk(e, &mut |x| {
        match x {
            Expr::Exists(_) | Expr::Subquery(_) | Expr::InSelect { .. } => return Err(sql_err(format!("subqueries prohibited in {}", ctx.name()))),
            Expr::Param(_) => return Err(sql_err(format!("parameters prohibited in {}", ctx.name()))),
            Expr::Col { table: Some(_), .. } if matches!(ctx, Ctx::Generated | Ctx::IndexExpr) => return Err(sql_err(format!("the \".\" operator prohibited in {}", ctx.name()))),
            Expr::Func { name, .. } if ctx != Ctx::Check && NON_DETERMINISTIC.contains(&name.as_str()) => return Err(sql_err(format!("non-deterministic functions prohibited in {}", ctx.name()))),
            Expr::Window { func, .. } => {
                let name = if let Expr::Func { name, .. } = &**func { name.as_str() } else { "" };
                return Err(sql_err(format!("misuse of window function {name}()")));
            }
            Expr::Func { name, args, star, .. } if super::func::is_aggregate(name, args.len(), *star) => return Err(sql_err(format!("misuse of aggregate function {name}()"))),
            _ => {}
        }
        Ok(())
    })
}

/// Whether a DEFAULT's expression is constant as sqlite3ExprIsConstantOrFunction takes it: no
/// column, parameter or subquery; functions are allowed.
fn constant(e: &Expr) -> bool {
    walk(e, &mut |x| match x {
        Expr::Col { .. } | Expr::Param(_) | Expr::Exists(_) | Expr::Subquery(_) | Expr::InSelect { .. } | Expr::Window { .. } | Expr::Raise(..) => Err(sql_err("")),
        _ => Ok(()),
    })
    .is_ok()
}

/// The name a term of PRIMARY KEY or UNIQUE names, its COLLATE taken off (a string is taken as
/// a name, sqlite3StringToId), or None for an expression.
fn term_column(e: &Expr) -> Option<&str> {
    let e = match e {
        Expr::Collate(a, _) => &**a,
        e => e,
    };
    match e {
        Expr::Col { table: None, name, .. } => Some(name),
        Expr::Lit(crate::value::Value::Text(s)) => Some(s),
        _ => None,
    }
}

fn strip_collate(e: &Expr) -> &Expr {
    match e {
        Expr::Collate(a, _) => a,
        e => e,
    }
}

/// An expression of the new table compiled against its columns, as SQLite resolves it there:
/// a name no column has, a function that doesn't exist, fails with SQLite's message.
fn resolve(db: &Database, def: &TableDef, text: &str) -> Result<()> {
    let q = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
    let mut cols: Vec<String> = def.columns.iter().map(|c| format!("NULL AS {}", q(&c.name))).collect();
    if !def.without_rowid {
        for n in ["rowid", "oid", "_rowid_"] {
            if !def.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n)) {
                cols.push(format!("NULL AS {n}"));
            }
        }
    }
    let sql = format!("SELECT {text} FROM (SELECT {}) AS {}", cols.join(", "), q(&def.name));
    // What this engine can't compile yet is left for when a row is checked, as before.
    let unsupported = |e: Error| if matches!(e, Error::Unsupported(_)) { Ok(()) } else { Err(e) };
    let Stmt::Select(sel) = (match super::parser::parse(&sql) {
        Ok(s) => s,
        Err(e) => return unsupported(e),
    }) else {
        return Ok(());
    };
    super::exec::compile_select(db, &sel).map(|_| ()).or_else(unsupported)
}

/// The checks of a new table's CREATE TABLE (after its name's, which the caller makes).
pub(crate) fn create_table(db: &Database, def: &TableDef) -> Result<()> {
    let n = &def.name;
    // Each column as far as it has been read: its collation, whether it is generated, has a
    // DEFAULT, is in the primary key.
    struct Col<'a> {
        name: &'a str,
        type_name: Option<&'a str>,
        coll: Option<String>,
        generated: bool,
        default: bool,
        pk: bool,
    }
    let mut cols: Vec<Col> = Vec::new();
    let mut has_pk = false;
    let mut autoinc = false;
    let std_type = |t: Option<&str>, want: &str| t.is_some_and(|t| t.eq_ignore_ascii_case(want));
    for c in &def.columns {
        if cols.iter().any(|x| x.name.eq_ignore_ascii_case(&c.name)) {
            return Err(sql_err(format!("duplicate column name: {}", c.name)));
        }
        cols.push(Col { name: &c.name, type_name: c.type_name.as_deref(), coll: None, generated: false, default: false, pk: false });
        let i = cols.len() - 1;
        for k in &c.cons {
            match k {
                ColCons::Default { expr, literal } => {
                    if !literal && !constant(expr) {
                        return Err(sql_err(format!("default value of column [{}] is not constant", c.name)));
                    }
                    if cols[i].generated {
                        return Err(sql_err("cannot use DEFAULT on a generated column"));
                    }
                    cols[i].default = true;
                }
                ColCons::PrimaryKey { desc, autoinc: ai } => {
                    if has_pk {
                        return Err(sql_err(format!("table \"{n}\" has more than one primary key")));
                    }
                    has_pk = true;
                    cols[i].pk = true;
                    if cols[i].generated {
                        return Err(sql_err("generated columns cannot be part of the PRIMARY KEY"));
                    }
                    if std_type(cols[i].type_name, "INTEGER") && !desc {
                        autoinc = *ai;
                    } else if *ai {
                        return Err(sql_err("AUTOINCREMENT is only allowed on an INTEGER PRIMARY KEY"));
                    }
                }
                ColCons::Unique | ColCons::Check(..) => {}
                ColCons::References { parent, parent_cols } => {
                    if parent_cols.len() > 1 {
                        return Err(sql_err(format!("foreign key on {} should reference only one column of table {parent}", c.name)));
                    }
                }
                ColCons::Collate(name) => {
                    if Coll::from_name(name).is_none() {
                        return Err(sql_err(format!("no such collation sequence: {name}")));
                    }
                    cols[i].coll = Some(name.clone());
                }
                ColCons::Generated { kind, .. } => {
                    let kind_ok = kind.as_deref().is_none_or(|k| k.eq_ignore_ascii_case("virtual") || k.eq_ignore_ascii_case("stored"));
                    if cols[i].default || !kind_ok {
                        return Err(sql_err(format!("error in generated column \"{}\"", c.name)));
                    }
                    cols[i].generated = true;
                    if cols[i].pk {
                        return Err(sql_err("generated columns cannot be part of the PRIMARY KEY"));
                    }
                }
            }
        }
    }
    let find = |name: &str| cols.iter().position(|c| c.name.eq_ignore_ascii_case(name));
    // An index of a PRIMARY KEY or UNIQUE constraint (sqlite3CreateIndex): each term a column of
    // the table, its collation known.
    let index_terms = |terms: &[IndexedTerm]| -> Result<()> {
        for t in terms {
            match term_column(&t.expr) {
                Some(name) if find(name).is_some() => {}
                // A bare "name" that names no column is a string: an expression.
                Some(_) if matches!(strip_collate(&t.expr), Expr::Col { dq: true, .. }) => return Err(sql_err("expressions prohibited in PRIMARY KEY and UNIQUE constraints")),
                Some(name) => return Err(sql_err(format!("no such column: {name}"))),
                None => {
                    let text = expr_columns(&t.expr);
                    if let Some(bad) = text.iter().find(|c| find(c).is_none()) {
                        return Err(sql_err(format!("no such column: {bad}")));
                    }
                    return Err(sql_err("expressions prohibited in PRIMARY KEY and UNIQUE constraints"));
                }
            }
            if let Expr::Collate(_, name) = &t.expr {
                if Coll::from_name(name).is_none() {
                    return Err(sql_err(format!("no such collation sequence: {name}")));
                }
            }
        }
        Ok(())
    };
    for k in &def.constraints {
        match k {
            TableCons::PrimaryKey { terms, autoinc: ai } => {
                if has_pk {
                    return Err(sql_err(format!("table \"{n}\" has more than one primary key")));
                }
                has_pk = true;
                let mut last = None;
                for t in terms {
                    if let Some(ci) = term_column(&t.expr).and_then(find) {
                        if cols[ci].generated {
                            return Err(sql_err("generated columns cannot be part of the PRIMARY KEY"));
                        }
                        last = Some(ci);
                    }
                }
                if terms.len() == 1 && last.is_some_and(|ci| std_type(cols[ci].type_name, "INTEGER")) {
                    autoinc = *ai;
                } else if *ai {
                    return Err(sql_err("AUTOINCREMENT is only allowed on an INTEGER PRIMARY KEY"));
                } else {
                    index_terms(terms)?;
                }
            }
            TableCons::Unique { terms } => index_terms(terms)?,
            TableCons::Check(..) => {}
            TableCons::ForeignKey { cols: from, parent_cols, .. } => {
                if !parent_cols.is_empty() && parent_cols.len() != from.len() {
                    return Err(sql_err("number of columns in foreign key does not match the number of columns in the referenced table"));
                }
                if let Some(bad) = from.iter().find(|c| find(c).is_none()) {
                    return Err(sql_err(format!("unknown column \"{bad}\" in foreign key definition")));
                }
            }
        }
    }
    // sqlite3EndTable.
    if def.strict {
        for c in &cols {
            match c.type_name {
                None => return Err(sql_err(format!("missing datatype for {n}.{}", c.name))),
                Some(t) if !STD_TYPES.iter().any(|s| s.eq_ignore_ascii_case(t)) => return Err(sql_err(format!("unknown datatype for {n}.{}: \"{t}\"", c.name))),
                _ => {}
            }
        }
    }
    if def.without_rowid {
        if autoinc {
            return Err(sql_err("AUTOINCREMENT not allowed on WITHOUT ROWID tables"));
        }
        if !has_pk {
            return Err(sql_err(format!("PRIMARY KEY missing on table {n}")));
        }
    }
    let checks = def.columns.iter().flat_map(|c| c.cons.iter().filter_map(|k| if let ColCons::Check(e, t) = k { Some((e, t)) } else { None })).chain(def.constraints.iter().filter_map(|k| if let TableCons::Check(e, t) = k { Some((e, t)) } else { None }));
    for (e, text) in checks {
        prohibited(e, Ctx::Check)?;
        resolve(db, def, text)?;
    }
    for c in &def.columns {
        for k in &c.cons {
            if let ColCons::Generated { expr, text, .. } = k {
                prohibited(expr, Ctx::Generated)?;
                if super::lexer::tokenize(text).is_ok_and(|t| t.iter().any(|t| t.k == super::lexer::K::Word && ["CURRENT_TIME", "CURRENT_DATE", "CURRENT_TIMESTAMP"].iter().any(|w| t.text.eq_ignore_ascii_case(w)))) {
                    return Err(sql_err("non-deterministic functions prohibited in generated columns"));
                }
                resolve(db, def, text)?;
            }
        }
    }
    if cols.iter().any(|c| c.generated) && cols.iter().all(|c| c.generated) {
        return Err(sql_err("must have at least one non-generated column"));
    }
    Ok(())
}

/// The plain column names an expression reads.
fn expr_columns(e: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    let _ = walk(e, &mut |x| {
        if let Expr::Col { table: None, name, dq: false } = x {
            out.push(name.clone());
        }
        Ok(())
    });
    out
}
