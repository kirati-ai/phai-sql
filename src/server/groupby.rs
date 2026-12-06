//! MySQL 8's ONLY_FULL_GROUP_BY (docs/dialect.md, 10): in a query that aggregates, every column
//! the SELECT list, HAVING or ORDER BY uses must be grouped by, inside an aggregate, or of a
//! table whose whole PRIMARY KEY is grouped by (MySQL's functional dependence through the key).
//! SQLite takes such a query and answers with some row's value; MySQL refuses it, and so does the
//! server, with MySQL's errors 1055 and 1140.
//!
//! MySQL finds more functional dependences than this (a column equal to a constant in WHERE, a
//! UNIQUE NOT NULL key, joins on keys), so a few queries it takes are refused here: refused,
//! never answered differently.

use crate::database::Database;
use crate::sql::ast::{Core, Expr, OrderTerm, ResultCol, Select, Source};

const AGGREGATES: [&str; 10] = ["count", "sum", "avg", "min", "max", "total", "group_concat", "string_agg", "json_group_array", "json_group_object"];

fn is_aggregate(e: &Expr) -> bool {
    matches!(e, Expr::Func { name, .. } if AGGREGATES.iter().any(|a| a.eq_ignore_ascii_case(name)))
}

/// Whether an expression holds an aggregate (outside subqueries and windows).
fn has_aggregate(e: &Expr) -> bool {
    let mut found = false;
    walk(e, &mut |x| {
        if is_aggregate(x) {
            found = true;
            return false;
        }
        !matches!(x, Expr::Subquery(_) | Expr::Exists(_) | Expr::InSelect { .. } | Expr::Window { .. })
    });
    found
}

/// Visits `e` and, while `f` says so, what is inside it.
fn walk(e: &Expr, f: &mut dyn FnMut(&Expr) -> bool) {
    if !f(e) {
        return;
    }
    let mut go = |x: &Expr| walk(x, f);
    match e {
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => go(a),
        Expr::Bin(_, a, b) => {
            go(a);
            go(b);
        }
        Expr::Is { l, r, .. } => {
            go(l);
            go(r);
        }
        Expr::Between { e, lo, hi, .. } => {
            go(e);
            go(lo);
            go(hi);
        }
        Expr::InList { e, list, .. } => {
            go(e);
            list.iter().for_each(go);
        }
        Expr::InSelect { e, .. } => go(e),
        Expr::Like { e, pat, esc, .. } => {
            go(e);
            go(pat);
            if let Some(x) = esc {
                go(x);
            }
        }
        Expr::Case { base, whens, otherwise } => {
            if let Some(b) = base {
                go(b);
            }
            for (w, t) in whens {
                go(w);
                go(t);
            }
            if let Some(o) = otherwise {
                go(o);
            }
        }
        Expr::Func { args, .. } => args.iter().for_each(go),
        Expr::Row(v) => v.iter().for_each(go),
        _ => {}
    }
}

/// An expression's shape, for comparing a selected one with a grouped one.
fn key(e: &Expr) -> String {
    format!("{e:?}").to_ascii_lowercase()
}

struct Tab {
    /// The name the query knows it by (its alias, or its name), lower-cased.
    name: String,
    columns: Vec<String>,
    pk: Vec<String>,
}

fn tables(db: &Database, src: &Source, out: &mut Vec<Tab>) {
    if let Source::Table { name, alias, .. } = src {
        if let Some(t) = db.table(name) {
            let mut pk: Vec<String> = t.primary_key.iter().map(|c| c.to_ascii_lowercase()).collect();
            if let Some(a) = t.rowid_alias {
                pk = vec![t.columns[a].name.to_ascii_lowercase()];
            }
            out.push(Tab { name: alias.as_deref().unwrap_or(name).to_ascii_lowercase(), columns: t.columns.iter().map(|c| c.name.to_ascii_lowercase()).collect(), pk });
        }
    }
}

/// The first column the query block uses that MySQL would refuse, with the error to give.
pub(crate) fn check(db: &Database, dbname: &str, sel: &Select) -> Option<(u16, String)> {
    for core in std::iter::once(&sel.first).chain(sel.rest.iter().map(|(_, c)| c)) {
        let Core::Select { cols, from, group, having, .. } = core else { continue };
        let order: &[OrderTerm] = if sel.rest.is_empty() { &sel.order } else { &[] };
        let aggregated = !group.is_empty() || cols.iter().any(|c| matches!(c, ResultCol::Expr(e, ..) if has_aggregate(e))) || having.as_ref().is_some_and(has_aggregate);
        if !aggregated {
            continue;
        }
        let mut tabs = Vec::new();
        if let Some(f) = from {
            tables(db, &f.first, &mut tabs);
            for j in &f.joins {
                tables(db, &j.src, &mut tabs);
            }
        }
        // The table a column is of: its qualifier, or the one table that has it.
        let owner = |table: &Option<String>, name: &str| -> Option<usize> {
            let n = name.to_ascii_lowercase();
            match table {
                Some(t) => tabs.iter().position(|x| x.name == t.to_ascii_lowercase()),
                None => tabs.iter().position(|x| x.columns.contains(&n)),
            }
        };
        let mut grouped: Vec<String> = group.iter().map(key).collect();
        // GROUP BY a SELECT list's alias (a name no table has: MySQL looks in FROM first) or its
        // position (GROUP BY 1): that expression is grouped.
        for g in group {
            let picked = match g {
                Expr::Col { table: None, name, .. } if owner(&None, name).is_none() => cols.iter().find_map(|c| match c {
                    ResultCol::Expr(e, Some(a), _) if a.eq_ignore_ascii_case(name) => Some(e),
                    _ => None,
                }),
                Expr::Lit(crate::value::Value::Integer(n)) if *n >= 1 => match cols.get(*n as usize - 1) {
                    Some(ResultCol::Expr(e, ..)) => Some(e),
                    _ => None,
                },
                _ => None,
            };
            if let Some(e) = picked {
                grouped.push(key(e));
            }
        }
        let grouped_cols: Vec<(Option<usize>, String)> = group
            .iter()
            .filter_map(|g| match g {
                Expr::Col { table, name, .. } => Some((owner(table, name), name.to_ascii_lowercase())),
                _ => None,
            })
            .collect();
        let determined: Vec<usize> = (0..tabs.len()).filter(|&i| !tabs[i].pk.is_empty() && tabs[i].pk.iter().all(|p| grouped_cols.iter().any(|(o, n)| *o == Some(i) && n == p))).collect();
        let aliases: Vec<String> = cols.iter().filter_map(|c| match c {
            ResultCol::Expr(_, Some(a), _) => Some(a.to_ascii_lowercase()),
            _ => None,
        }).collect();
        // A column that isn't allowed, as MySQL names it (db.table.column).
        let bad_in = |e: &Expr, alias_ok: bool| -> Option<String> {
            let mut bad = None;
            walk(e, &mut |x| {
                if bad.is_some() || is_aggregate(x) || grouped.contains(&key(x)) || matches!(x, Expr::Subquery(_) | Expr::Exists(_) | Expr::InSelect { .. } | Expr::Window { .. }) {
                    return false;
                }
                if let Expr::Col { table, name, .. } = x {
                    let n = name.to_ascii_lowercase();
                    if alias_ok && table.is_none() && aliases.contains(&n) {
                        return false;
                    }
                    let o = owner(table, name);
                    let ok = grouped_cols.iter().any(|(go, gn)| *gn == n && (go == &o || table.is_none())) || o.is_some_and(|i| determined.contains(&i));
                    if !ok {
                        let t = o.map(|i| tabs[i].name.clone()).or(table.clone()).unwrap_or_default();
                        bad = Some(format!("{dbname}.{t}.{name}"));
                    }
                    return false;
                }
                true
            });
            bad
        };
        let refuse = |n: usize, col: String| -> (u16, String) {
            if group.is_empty() {
                (1140, format!("In aggregated query without GROUP BY, expression #{n} of SELECT list contains nonaggregated column '{col}'; this is incompatible with sql_mode=only_full_group_by"))
            } else {
                (1055, format!("Expression #{n} of SELECT list is not in GROUP BY clause and contains nonaggregated column '{col}' which is not functionally dependent on columns in GROUP BY clause; this is incompatible with sql_mode=only_full_group_by"))
            }
        };
        for (i, c) in cols.iter().enumerate() {
            match c {
                ResultCol::Expr(e, ..) => {
                    if let Some(col) = bad_in(e, false) {
                        return Some(refuse(i + 1, col));
                    }
                }
                ResultCol::Star | ResultCol::TableStar(_) => {
                    let which: Vec<usize> = match c {
                        ResultCol::TableStar(t) => tabs.iter().position(|x| x.name == t.to_ascii_lowercase()).into_iter().collect(),
                        _ => (0..tabs.len()).collect(),
                    };
                    for ti in which {
                        if determined.contains(&ti) {
                            continue;
                        }
                        if let Some(col) = tabs[ti].columns.iter().find(|cn| !grouped_cols.iter().any(|(o, n)| n == *cn && *o == Some(ti))) {
                            return Some(refuse(i + 1, format!("{dbname}.{}.{col}", tabs[ti].name)));
                        }
                    }
                }
            }
        }
        if let Some(h) = having {
            if let Some(col) = bad_in(h, true) {
                return Some((1463, format!("Non-grouping field '{}' is used in HAVING clause", col.rsplit('.').next().unwrap_or(&col))));
            }
        }
        for (i, o) in order.iter().enumerate() {
            if let Some(col) = bad_in(&o.e, true) {
                return Some((1055, format!("Expression #{} of ORDER BY clause is not in GROUP BY clause and contains nonaggregated column '{col}' which is not functionally dependent on columns in GROUP BY clause; this is incompatible with sql_mode=only_full_group_by", i + 1)));
            }
        }
    }
    None
}
