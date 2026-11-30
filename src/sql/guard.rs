//! Private columns and an AI's connection (docs/blueprint.md, "AI agents and private data", and
//! its review's rule on masking).
//!
//! `_phai_columns(table, column, label, mask)` labels columns `personal` or `secret`. For a
//! connection with the role `ai` or `guest`:
//! - a labelled column may appear **only bare in the select list** of the statement itself (or
//!   through `*`), and what comes back is its masked value;
//! - anywhere else - WHERE, HAVING, ORDER BY (also by its position or alias), GROUP BY, a join,
//!   DISTINCT, a set operation, inside any expression, function, aggregate, window, CASE or
//!   subquery, a view or CTE - the whole statement is refused, naming the column, so that no
//!   answer depends on the real value (`WHERE phone = '0812345678'` answering "one row" would let
//!   it test guesses);
//! - when a name could be a labelled column (the same name in two tables, a qualifier this check
//!   can't follow), it counts as labelled: refused rather than leaked.
//!
//! **The owner's exception:** `_phai_columns.lookups_per_minute` (an optional column) lets such a
//! connection look a labelled column up by exact value, `WHERE phone = '0812345678'` (one of the
//! WHERE's AND-ed conditions, against a constant or a parameter), at most that many times a minute;
//! each lookup tells whether the value is there, so the limit is what keeps guessing slow.
//!
//! The rule is stored, never a masked copy: the real value stays in the file, under the file's
//! encryption, and the mask is applied as each answer is made.

use std::collections::HashSet;

use super::ast::*;
use crate::database::Database;
use crate::error::{Error, Result};
use crate::value::Value;

pub(crate) const COLUMNS_TABLE: &str = "_phai_columns";

/// How a labelled value is shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Mask {
    /// Nothing of it: `***`.
    Hidden,
    /// The first `head` and last `tail` characters kept, the others `*`.
    Keep(usize, usize),
    /// An e-mail: the first character of the name and the whole domain.
    Email,
    /// An address: only its last two words (the province and postal code, say).
    Address,
}

impl Mask {
    /// The mask column's text: `phone`, `national_id`, `email`, `address`, `keep:H,T`, or none
    /// (for `secret`, or no mask given: hidden).
    fn parse(label: &str, mask: Option<&str>) -> Mask {
        if label.eq_ignore_ascii_case("secret") {
            return Mask::Hidden;
        }
        match mask.map(|m| m.trim().to_ascii_lowercase()).as_deref() {
            Some("phone") => Mask::Keep(3, 2),
            Some("national_id") => Mask::Keep(1, 3),
            Some("email") => Mask::Email,
            Some("address") => Mask::Address,
            Some(m) if m.starts_with("keep:") => {
                let mut it = m[5..].split(',').map(|x| x.trim().parse::<usize>().unwrap_or(0));
                Mask::Keep(it.next().unwrap_or(0), it.next().unwrap_or(0))
            }
            _ => Mask::Hidden,
        }
    }

    pub(crate) fn apply(&self, v: &Value) -> Value {
        let text = match v {
            Value::Null => return Value::Null,
            Value::Text(s) => s.clone(),
            Value::Integer(i) => i.to_string(),
            Value::Real(r) => r.to_string(),
            Value::Blob(_) => return Value::Text("***".into()),
        };
        let chars: Vec<char> = text.chars().collect();
        let out = match self {
            Mask::Hidden => "***".to_string(),
            Mask::Keep(h, t) => {
                // Never more than half of it shown.
                let keep = (*h + *t).min(chars.len() / 2);
                let h = (*h).min(keep);
                let t = keep - h;
                chars.iter().enumerate().map(|(i, c)| if i < h || i >= chars.len() - t { *c } else { '*' }).collect()
            }
            Mask::Email => match text.split_once('@') {
                Some((name, domain)) => format!("{}***@{domain}", name.chars().next().map(String::from).unwrap_or_default()),
                None => "***".into(),
            },
            Mask::Address => {
                let words: Vec<&str> = text.split_whitespace().collect();
                if words.len() <= 2 {
                    "***".into()
                } else {
                    format!("*** {}", words[words.len() - 2..].join(" "))
                }
            }
        };
        Value::Text(out)
    }
}

/// The labelled columns: (table, column) lower-cased, and the mask.
pub(crate) struct Labels(Vec<(String, String, Mask)>, Vec<(String, String, u32)>);

impl Labels {
    pub(crate) fn load(db: &Database) -> Result<Labels> {
        let Some(t) = db.cached_table(COLUMNS_TABLE) else { return Ok(Labels(Vec::new(), Vec::new())) };
        let lookups = if t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("lookups_per_minute")) { "lookups_per_minute" } else { "0" };
        let r = db.query_unguarded(&format!("SELECT \"table\", \"column\", label, mask, {lookups} FROM {COLUMNS_TABLE}"))?;
        let allowed: Vec<(String, String, u32)> = r
            .rows
            .iter()
            .filter_map(|row| match (&row[0], &row[1], &row[4]) {
                (Value::Text(t), Value::Text(c), Value::Integer(n)) if *n > 0 => Some((t.to_ascii_lowercase(), c.to_ascii_lowercase(), (*n).min(i64::from(u32::MAX)) as u32)),
                _ => None,
            })
            .collect();
        let text = |v: &Value| match v {
            Value::Text(s) => Some(s.clone()),
            _ => None,
        };
        Ok(Labels(
            r.rows
                .iter()
                .filter_map(|row| {
                    let (t, c, l) = (text(&row[0])?, text(&row[1])?, text(&row[2])?);
                    Some((t.to_ascii_lowercase(), c.to_ascii_lowercase(), Mask::parse(&l, text(&row[3]).as_deref())))
                })
                .collect(),
            allowed,
        ))
    }

    pub(crate) fn mask_of(&self, table: &str, col: &str) -> Option<Mask> {
        self.of(table, col).cloned()
    }

    pub(crate) fn has(&self, table: &str, col: &str) -> bool {
        self.of(table, col).is_some()
    }

    fn of(&self, table: &str, col: &str) -> Option<&Mask> {
        self.0.iter().find(|(t, c, _)| t.eq_ignore_ascii_case(table) && c.eq_ignore_ascii_case(col)).map(|(_, _, m)| m)
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(_, c, _)| c.as_str())
    }
}

const REFUSED: &str = "this connection may not use private data that way: ";

fn refuse(what: String) -> Error {
    Error::Sql(format!("{REFUSED}{what}"))
}

/// The tables a statement reads (its aliases and real names), views and CTEs aside.
struct Scope {
    /// (name or alias, lower-cased; the real table).
    tables: Vec<(String, String)>,
    ctes: HashSet<String>,
    /// The statement's result aliases of labelled columns (`phone AS p`: p, lower-cased; the
    /// real table; the column). SQLite lets an alias stand for its expression in WHERE, GROUP BY,
    /// HAVING and ORDER BY (and their subqueries), so there it is the labelled column itself.
    aliases: Vec<(String, String, String)>,
}

struct Check<'a> {
    db: &'a Database,
    labels: &'a Labels,
    scope: Scope,
    /// The exact-match lookups the statement makes (table.column, and its limit a minute).
    lookups: Vec<(String, u32)>,
    /// Checking a view's own SELECT (its tables aren't held to the tables shared: the view is),
    /// and how many views deep.
    in_view: usize,
}

/// How deep views over views are followed before the statement is refused.
const VIEW_DEPTH: usize = 64;

/// An ORDER BY or GROUP BY term that is a result column's position (`2`, `+2`, `2 COLLATE x`,
/// as SQLite's resolveOrderGroupBy reads it): the column's index.
fn position(e: &Expr) -> Option<usize> {
    match e {
        Expr::Lit(Value::Integer(n)) if *n >= 1 => Some(*n as usize - 1),
        Expr::Collate(a, _) | Expr::Unary(UnOp::Pos, a) => position(a),
        _ => None,
    }
}

/// An ORDER BY term that names a result column by its alias (behind any COLLATE).
fn alias_position(e: &Expr, cols: &[ResultCol]) -> Option<usize> {
    match e {
        Expr::Col { table: None, name, .. } => cols.iter().position(|c| matches!(c, ResultCol::Expr(_, Some(a), _) if a.eq_ignore_ascii_case(name))),
        Expr::Collate(a, _) => alias_position(a, cols),
        _ => None,
    }
}

/// The AND-ed conditions of a WHERE.
fn conjuncts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::Bin(crate::sql::ast::BinOp::And, a, b) => {
            conjuncts(a, out);
            conjuncts(b, out);
        }
        e => out.push(e),
    }
}

impl Check<'_> {
    fn sources(&mut self, src: &Source) -> Result<()> {
        match src {
            Source::Table { name, alias, .. } => {
                let lc = name.to_ascii_lowercase();
                if self.scope.ctes.contains(&lc) {
                    return Ok(());
                }
                if lc == crate::sql::dml::AUDIT_TABLE || lc.starts_with("_phai_audit") {
                    return Err(refuse(format!("{name} holds statements as they were written, values and all")));
                }
                // Only the tables (and views) the person chose for this connection (a view's own
                // tables come with it).
                if let Some(allowed) = self.db.readable_tables().filter(|_| self.in_view == 0) {
                    if !allowed.iter().any(|a| a.eq_ignore_ascii_case(name)) {
                        return Err(refuse(format!("{name} isn't one of the tables shared with this connection")));
                    }
                }
                if let Some(v) = self.db.cached_views().iter().find(|v| v.name.eq_ignore_ascii_case(name)) {
                    let sql = v.sql.to_ascii_lowercase();
                    if let Some(c) = self.labels.names().find(|c| sql.contains(c)) {
                        return Err(refuse(format!("the view {} reads the private column {c}", v.name)));
                    }
                    // Its SELECT checked as a subquery is (no bare place for a labelled column,
                    // `*` over its table included), and so each view it reads in turn.
                    if self.in_view >= VIEW_DEPTH {
                        return Err(refuse(format!("the view {} is nested too deep to be checked", v.name)));
                    }
                    let (_, sel) = super::parser::parse_view(&v.sql)?;
                    let mut c = Check { db: self.db, labels: self.labels, scope: Scope { tables: Vec::new(), ctes: HashSet::new(), aliases: Vec::new() }, lookups: Vec::new(), in_view: self.in_view + 1 };
                    return match c.select(&sel, false) {
                        Err(Error::Sql(m)) if m.starts_with(REFUSED) && !m.contains("the view ") => Err(refuse(format!("the view {} reads a private column ({})", v.name, &m[REFUSED.len()..]))),
                        r => r.map(|_| ()),
                    };
                }
                self.scope.tables.push((alias.as_deref().unwrap_or(name).to_ascii_lowercase(), name.clone()));
                Ok(())
            }
            Source::Sub { sel, .. } => self.inner(sel),
            Source::Func { args, .. } => args.iter().try_for_each(|a| self.expr(a)),
            Source::Window { input, .. } => self.inner(input),
        }
    }

    /// A column a name may be (labelled, by its table's name or alias): the first that is.
    fn labelled(&self, table: &Option<String>, name: &str) -> Option<(String, &Mask)> {
        match table {
            Some(q) => {
                let q = q.to_ascii_lowercase();
                self.scope.tables.iter().filter(|(a, real)| *a == q || real.eq_ignore_ascii_case(&q)).find_map(|(_, real)| self.labels.of(real, name).map(|m| (format!("{real}.{name}"), m)))
            }
            None => self.scope.tables.iter().find_map(|(_, real)| self.labels.of(real, name).map(|m| (format!("{real}.{name}"), m))).or_else(|| {
                // A result alias of a labelled column (counted so even where a table's column
                // of that name would come first: refused rather than leaked).
                self.scope.aliases.iter().filter(|(a, _, _)| a.eq_ignore_ascii_case(name)).find_map(|(_, real, col)| self.labels.of(real, col).map(|m| (format!("{real}.{col}"), m)))
            }),
        }
    }

    /// Anywhere but bare in the statement's own select list: a labelled column refuses it.
    fn expr(&self, e: &Expr) -> Result<()> {
        let mut bad = None;
        self.walk(e, &mut |x| {
            if let Expr::Col { table, name, .. } = x {
                if let Some((full, _)) = self.labelled(table, name) {
                    bad.get_or_insert(full);
                }
            }
        })?;
        match bad {
            Some(c) => Err(refuse(format!("the private column {c} may only be selected as it is (its value comes back masked), not used in a condition, an order, a group, a join or any expression"))),
            None => Ok(()),
        }
    }

    fn walk(&self, e: &Expr, f: &mut dyn FnMut(&Expr)) -> Result<()> {
        f(e);
        match e {
            Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => self.walk(a, f),
            Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => {
                self.walk(a, f)?;
                self.walk(b, f)
            }
            Expr::Between { e, lo, hi, .. } => {
                self.walk(e, f)?;
                self.walk(lo, f)?;
                self.walk(hi, f)
            }
            Expr::InList { e, list, .. } => {
                self.walk(e, f)?;
                list.iter().try_for_each(|x| self.walk(x, f))
            }
            Expr::Like { e, pat, esc, .. } => {
                self.walk(e, f)?;
                self.walk(pat, f)?;
                esc.as_ref().map_or(Ok(()), |x| self.walk(x, f))
            }
            Expr::Case { base, whens, otherwise } => {
                if let Some(b) = base {
                    self.walk(b, f)?;
                }
                for (w, t) in whens {
                    self.walk(w, f)?;
                    self.walk(t, f)?;
                }
                otherwise.as_ref().map_or(Ok(()), |x| self.walk(x, f))
            }
            Expr::Func { args, .. } | Expr::Row(args) => args.iter().try_for_each(|x| self.walk(x, f)),
            Expr::Window { func, filter, over } => {
                self.walk(func, f)?;
                if let Some(x) = filter {
                    self.walk(x, f)?;
                }
                if let WindowOver::Spec(s) = over {
                    for x in &s.partition {
                        self.walk(x, f)?;
                    }
                    for o in &s.order {
                        self.walk(&o.e, f)?;
                    }
                }
                Ok(())
            }
            // A subquery: its own tables, and no bare place at all for a labelled column.
            Expr::InSelect { e, sel, .. } => {
                self.walk(e, f)?;
                self.inner(sel)
            }
            Expr::Exists(sel) | Expr::Subquery(sel) => self.inner(sel),
            _ => Ok(()),
        }
    }

    /// `labelled = constant` on a column the owner allows lookups on: the column and its limit.
    fn lookup(&self, e: &Expr) -> Option<(String, u32)> {
        let Expr::Bin(crate::sql::ast::BinOp::Eq, a, b) = e else { return None };
        let (col, other) = match (&**a, &**b) {
            (Expr::Col { table, name, .. }, o) | (o, Expr::Col { table, name, .. }) => ((table, name), o),
            _ => return None,
        };
        if !matches!(other, Expr::Lit(v) if !matches!(v, crate::value::Value::Null)) && !matches!(other, Expr::Param(_)) {
            return None;
        }
        let (full, _) = self.labelled(col.0, col.1)?;
        let (t, c) = full.split_once('.')?;
        self.labels.1.iter().find(|(lt, lc, _)| lt.eq_ignore_ascii_case(t) && lc.eq_ignore_ascii_case(c)).map(|(_, _, n)| (full.clone(), *n))
    }

    fn inner(&self, sel: &Select) -> Result<()> {
        let mut c = Check { db: self.db, labels: self.labels, scope: Scope { tables: self.scope.tables.clone(), ctes: self.scope.ctes.clone(), aliases: self.scope.aliases.clone() }, lookups: Vec::new(), in_view: self.in_view };
        c.select(sel, false).map(|_| ())
    }

    /// Checks a SELECT; for the statement itself (`top`), gives each result column's mask.
    fn select(&mut self, sel: &Select, top: bool) -> Result<Vec<Option<Mask>>> {
        for cte in &sel.with {
            self.scope.ctes.insert(cte.name.to_ascii_lowercase());
        }
        for cte in &sel.with {
            self.inner(&cte.sel)?;
        }
        let compound = !sel.rest.is_empty();
        let mut masks = Vec::new();
        for (k, core) in std::iter::once(&sel.first).chain(sel.rest.iter().map(|(_, c)| c)).enumerate() {
            let Core::Select { distinct, cols, from, filter, group, having } = core else {
                if let Core::Values(rows) = core {
                    for r in rows {
                        r.iter().try_for_each(|e| self.expr(e))?;
                    }
                }
                continue;
            };
            let outer = std::mem::take(&mut self.scope.tables);
            self.scope.tables = outer.clone();
            if let Some(f) = from {
                self.sources(&f.first)?;
                for j in &f.joins {
                    self.sources(&j.src)?;
                    if let Some(on) = &j.on {
                        self.expr(on)?;
                    }
                    for u in &j.using {
                        self.expr(&Expr::Col { table: None, name: u.clone(), dq: false })?;
                    }
                }
            }
            // Bare is allowed only in the statement's own, single, non-DISTINCT select list.
            let bare_ok = top && !compound && !distinct && k == 0;
            // Its aliases of labelled columns, for the clauses that may name them (only the
            // statement's own select list has any: elsewhere a labelled column is refused).
            if top && !compound && k == 0 {
                for c in cols {
                    if let ResultCol::Expr(Expr::Col { table, name, .. }, Some(a), _) = c {
                        if let Some((full, _)) = self.labelled(table, name) {
                            if let Some((t, col)) = full.split_once('.') {
                                self.scope.aliases.push((a.to_ascii_lowercase(), t.to_string(), col.to_string()));
                            }
                        }
                    }
                }
            }
            if let Some(w) = filter {
                let mut conds = Vec::new();
                conjuncts(w, &mut conds);
                for cnd in conds {
                    // The owner's exception, in the statement's own WHERE only.
                    if top && !compound && k == 0 {
                        if let Some(hit) = self.lookup(cnd) {
                            self.lookups.push(hit);
                            continue;
                        }
                    }
                    self.expr(cnd)?;
                }
            }
            for g in group {
                self.expr(g)?;
            }
            if let Some(h) = having {
                self.expr(h)?;
            }
            for c in cols {
                match c {
                    ResultCol::Expr(Expr::Col { table, name, .. }, ..) if bare_ok => masks.push(self.labelled(table, name).map(|(_, m)| m.clone())),
                    ResultCol::Expr(e, ..) => {
                        self.expr(e)?;
                        masks.push(None);
                    }
                    ResultCol::Star | ResultCol::TableStar(_) => {
                        let natural = from.as_ref().is_some_and(|f| f.joins.iter().any(|j| j.natural || !j.using.is_empty()));
                        // Each source a table (not a view, a CTE, a subquery or a function, whose
                        // columns aren't counted here: the masks would land on the wrong ones).
                        let only_tables = from.as_ref().is_some_and(|f| {
                            std::iter::once(&f.first).chain(f.joins.iter().map(|j| &j.src)).all(|s| matches!(s, Source::Table { name, .. } if !self.scope.ctes.contains(&name.to_ascii_lowercase()) && self.db.cached_table(name).is_some()))
                        });
                        let any_label = self.scope.tables.iter().any(|(_, real)| self.labels.0.iter().any(|(t, _, _)| t.eq_ignore_ascii_case(real)));
                        if any_label && (!bare_ok || natural || !only_tables) {
                            return Err(refuse("* over a table with private columns here (name the columns instead)".into()));
                        }
                        let which: Vec<(String, String)> = match c {
                            ResultCol::TableStar(t) => self.scope.tables.iter().filter(|(a, real)| a.eq_ignore_ascii_case(t) || real.eq_ignore_ascii_case(t)).cloned().collect(),
                            _ => self.scope.tables[outer.len()..].to_vec(),
                        };
                        if any_label && which.is_empty() {
                            return Err(refuse("* over a table with private columns here (name the columns instead)".into()));
                        }
                        for (_, real) in which {
                            let t = self.db.cached_table(&real).ok_or_else(|| Error::Sql(format!("no such table: {real}")))?;
                            for col in &t.columns {
                                masks.push(self.labels.of(&real, &col.name).cloned());
                            }
                        }
                    }
                }
            }
            if bare_ok {
                // GROUP BY a labelled result column by its position groups by its real value.
                if group.iter().any(|g| position(g).is_some_and(|p| masks.get(p).is_some_and(Option::is_some))) {
                    return Err(refuse("GROUP BY a private column (by its position) groups by its real value".into()));
                }
            }
            if k == 0 && top && !compound {
                // ORDER BY a labelled result column, by its position or alias, orders by its value.
                for o in &sel.order {
                    let pos = position(&o.e).or_else(|| alias_position(&o.e, cols));
                    if pos.is_some_and(|p| masks.get(p).is_some_and(Option::is_some)) {
                        return Err(refuse("ORDER BY a private column (by its position or name) orders by its real value".into()));
                    }
                    self.expr(&o.e)?;
                }
            }
            self.scope.tables = outer;
            // Once more with this core's tables, for ORDER BY of a compound and LIMIT.
            if let Some(f) = from {
                self.sources(&f.first)?;
                for j in &f.joins {
                    self.sources(&j.src)?;
                }
            }
        }
        if !(top && !compound) {
            for o in &sel.order {
                self.expr(&o.e)?;
            }
        }
        for x in sel.limit.iter().chain(sel.offset.iter()) {
            self.expr(x)?;
        }
        Ok(masks)
    }
}

/// For a connection with the role `ai` or `guest`: the statement's result masks, or the refusal.
/// For a connection with the role `ai` or `guest`: the statement's result masks and the lookups
/// it makes (for the caller to count against their limits), or the refusal.
pub(crate) fn check_select(db: &Database, labels: &Labels, sel: &Select) -> Result<(Vec<Option<Mask>>, Vec<(String, u32)>)> {
    let mut c = Check { db, labels, scope: Scope { tables: Vec::new(), ctes: HashSet::new(), aliases: Vec::new() }, lookups: Vec::new(), in_view: 0 };
    let masks = c.select(sel, true)?;
    Ok((masks, c.lookups))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks() {
        let t = |m: Mask, s: &str| match m.apply(&Value::Text(s.into())) {
            Value::Text(x) => x,
            v => panic!("{v:?}"),
        };
        assert_eq!(t(Mask::parse("personal", Some("phone")), "0812345678"), "081*****78");
        assert_eq!(t(Mask::parse("personal", Some("national_id")), "1234567890123"), "1*********123");
        assert_eq!(t(Mask::parse("personal", Some("email")), "somchai@example.co.th"), "s***@example.co.th");
        assert_eq!(t(Mask::parse("personal", Some("address")), "99/1 ถนนสุขุมวิท กรุงเทพ 10110"), "*** กรุงเทพ 10110");
        assert_eq!(t(Mask::parse("secret", Some("phone")), "0812345678"), "***");
        assert_eq!(t(Mask::parse("personal", None), "x"), "***");
        // Never more than half shown, however the pattern is written.
        assert_eq!(t(Mask::parse("personal", Some("keep:5,5")), "12345678"), "1234****");
        assert_eq!(Mask::Keep(3, 2).apply(&Value::Null), Value::Null);
        assert_eq!(Mask::Keep(3, 2).apply(&Value::Integer(812345678)), Value::Text("812*****8".into()));
    }
}
