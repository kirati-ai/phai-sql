//! ALTER TABLE ... RENAME TO, RENAME [COLUMN] ... TO and DROP [COLUMN], as
//! sqlite.org/lang_altertable.html describes them.
//!
//! **Renaming** rewrites the CREATE statements in sqlite_schema the way SQLite does: the name is
//! replaced, token by token, by the new one in double quotes. That covers:
//! - the table's own statement, and its self-references;
//! - its indexes, whose table name and SQLite's own `sqlite_autoindex_<table>_N` names change;
//! - other tables' `REFERENCES` to it;
//! - the views that read it.
//!
//! **In a view**, a table name counts where it follows FROM, JOIN or a comma of the FROM list,
//! or comes before a `.`. A column name counts anywhere in a view reading the table, but not as
//! an alias after AS. SQLite works this out from the view's parse; this is close to it. A
//! table with triggers can't be renamed yet: the triggers would need rewriting too.
//!
//! **Dropping a column** is refused, as SQLite refuses it, when the column is the PRIMARY KEY,
//! UNIQUE, indexed, in a foreign key, or named in a CHECK or a view. Otherwise the column's
//! definition is cut from the CREATE TABLE, and every row is written again without its value.

use super::dml::W;
use super::lexer::{tokenize, Token, K};
use crate::error::{Error, Result};
use crate::file::btree::Scan;
use crate::file::record;
use crate::schema::{self, Table};
use crate::value::Value;

/// What a schema rewrite does with one sqlite_schema row (type, name, tbl_name, sql): its new
/// name, tbl_name and sql, or None to leave it.
type SchemaEdit<'a> = dyn Fn(&str, &str, &str, Option<&str>) -> Result<Option<(String, String, Option<String>)>> + 'a;

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn is_name(t: &Token) -> bool {
    matches!(t.k, K::Word | K::Quoted)
}

fn kw(t: Option<&Token>, w: &str) -> bool {
    t.is_some_and(|t| t.k == K::Word && t.text.eq_ignore_ascii_case(w))
}

fn op(t: Option<&Token>, o: &str) -> bool {
    t.is_some_and(|t| t.k == K::Op && t.text == o)
}

/// `sql` with the tokens at `at` (indexes into `toks`) replaced by `new`: in double quotes, or
/// (`bare`, as SQLite does for a column renamed to a name given without quotes) bare where the
/// token replaced was bare too.
fn replace(sql: &str, toks: &[Token], at: &[usize], new: &str, bare: bool) -> String {
    let mut at = at.to_vec();
    at.sort_unstable();
    at.dedup();
    let mut out = String::with_capacity(sql.len() + 8);
    let mut from = 0;
    for &i in &at {
        out.push_str(&sql[from..toks[i].start]);
        if bare && toks[i].k == K::Word {
            out.push_str(new);
        } else {
            out.push_str(&quote(new));
        }
        from = toks[i].end;
    }
    out.push_str(&sql[from..]);
    out
}

/// The token after `(` at `open`'s matching `)`.
fn close_of(toks: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate().skip(open) {
        if op(Some(t), "(") {
            depth += 1;
        } else if op(Some(t), ")") {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
    }
    toks.len()
}

/// In a CREATE TABLE / INDEX / VIEW: where its own name is (after `CREATE [TEMP] kind [IF NOT
/// EXISTS] [schema.]`).
fn own_name(toks: &[Token]) -> Option<usize> {
    let mut i = 1;
    if kw(toks.get(i), "TEMP") || kw(toks.get(i), "TEMPORARY") {
        i += 1;
    }
    if kw(toks.get(i), "UNIQUE") {
        i += 1;
    }
    i += 1; // TABLE, INDEX or VIEW
    if kw(toks.get(i), "IF") {
        i += 3;
    }
    if op(toks.get(i + 1), ".") {
        i += 2;
    }
    toks.get(i).filter(|t| is_name(t)).map(|_| i)
}

/// The items of a CREATE TABLE's column list: (first token, one past the last), split at its
/// top-level commas.
fn items(toks: &[Token]) -> (usize, usize, Vec<(usize, usize)>) {
    let open = toks.iter().position(|t| op(Some(t), "(")).unwrap_or(toks.len());
    let close = close_of(toks, open);
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = open + 1;
    for i in open + 1..close {
        if op(toks.get(i), "(") {
            depth += 1;
        } else if op(toks.get(i), ")") {
            depth -= 1;
        } else if depth == 0 && op(toks.get(i), ",") {
            out.push((start, i));
            start = i + 1;
        }
    }
    out.push((start, close));
    (open, close, out)
}

/// `REFERENCES name [(cols)]` at `i`: the table name's token, and the columns' tokens.
fn references_at(toks: &[Token], i: usize) -> Option<(usize, Vec<usize>)> {
    let name = i + 1;
    toks.get(name).filter(|t| is_name(t))?;
    let mut cols = Vec::new();
    if op(toks.get(name + 1), "(") {
        let close = close_of(toks, name + 1);
        cols.extend((name + 2..close).filter(|&k| is_name(&toks[k])));
    }
    Some((name, cols))
}

/// In a view: the tokens naming `table` (after FROM, JOIN or a comma in the FROM list, or before
/// a `.`).
fn view_table_refs(toks: &[Token], table: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut in_from = false;
    for i in 0..toks.len() {
        let t = &toks[i];
        if kw(Some(t), "FROM") {
            in_from = true;
        } else if ["WHERE", "GROUP", "ORDER", "LIMIT", "HAVING", "UNION", "EXCEPT", "INTERSECT", "SELECT", "ON", "USING", "WINDOW"].iter().any(|w| kw(Some(t), w)) {
            in_from = false;
        }
        if !is_name(t) || !t.text.eq_ignore_ascii_case(table) {
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| toks.get(p));
        if kw(prev, "FROM") || kw(prev, "JOIN") || (in_from && op(prev, ",")) || op(toks.get(i + 1), ".") {
            out.push(i);
        }
    }
    out
}

/// The tokens of a view's text that are column `col` of table `table`, found as SQLite's
/// resolver finds them: each SELECT is a scope with the tables of its FROM (by name or alias);
/// `x.col` is the table's when `x` is the table there, a bare `col` when the nearest scope that
/// has a table with such a column has it from this table. `cols_of` gives a table's columns.
fn view_column_refs(toks: &[Token], table: &str, col: &str, cols_of: &dyn Fn(&str) -> Option<Vec<String>>) -> Vec<usize> {
    // A scope: its parent, the paren depth of its SELECT, its sources (table name if a table,
    // alias or name).
    struct Scope {
        parent: Option<usize>,
        depth: i32,
        sources: Vec<(Option<String>, String)>,
    }
    let mut scopes: Vec<Scope> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut scope_of = vec![None; toks.len()];
    let mut not_column = vec![false; toks.len()];
    let mut depth = 0i32;
    // Where in the current scope's FROM the next source starts.
    let mut in_from = false;
    let mut source_next = false;
    let clause_end = ["WHERE", "GROUP", "ORDER", "LIMIT", "HAVING", "WINDOW", "UNION", "EXCEPT", "INTERSECT", "RETURNING"];
    let join_words = ["JOIN", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "NATURAL", "ON", "USING"];
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if op(Some(t), "(") {
            depth += 1;
        } else if op(Some(t), ")") {
            depth -= 1;
            while open.last().is_some_and(|&s| scopes[s].depth > depth) {
                open.pop();
                in_from = false;
            }
        } else if kw(Some(t), "SELECT") {
            let parent = match open.last() {
                Some(&s) if scopes[s].depth == depth => {
                    open.pop();
                    scopes[s].parent
                }
                other => other.copied(),
            };
            scopes.push(Scope { parent, depth, sources: Vec::new() });
            open.push(scopes.len() - 1);
            in_from = false;
        }
        let cur = open.last().copied();
        scope_of[i] = cur;
        let at_scope = cur.is_some_and(|s| scopes[s].depth == depth);
        if at_scope && kw(Some(t), "FROM") {
            in_from = true;
            source_next = true;
            i += 1;
            continue;
        }
        if at_scope && clause_end.iter().any(|w| kw(Some(t), w)) {
            in_from = false;
        }
        if in_from && at_scope {
            if op(Some(t), ",") || kw(Some(t), "JOIN") {
                source_next = true;
            } else if kw(Some(t), "ON") || kw(Some(t), "USING") {
                source_next = false;
            } else if source_next && is_name(t) && !join_words.iter().any(|w| kw(Some(t), w)) {
                // name [. name] [[AS] alias]
                let mut name_at = i;
                if op(toks.get(i + 1), ".") && toks.get(i + 2).is_some_and(is_name) {
                    not_column[i] = true;
                    name_at = i + 2;
                }
                not_column[name_at] = true;
                let mut j = name_at + 1;
                if kw(toks.get(j), "AS") {
                    j += 1;
                }
                let alias = match toks.get(j) {
                    Some(a) if is_name(a) && !join_words.iter().any(|w| kw(Some(a), w)) && !clause_end.iter().any(|w| kw(Some(a), w)) && !kw(Some(a), "INDEXED") && !kw(Some(a), "NOT") => {
                        not_column[j] = true;
                        Some(a.text.clone())
                    }
                    _ => None,
                };
                let name = toks[name_at].text.clone();
                if let Some(s) = cur {
                    scopes[s].sources.push((Some(name.clone()), alias.unwrap_or(name)));
                }
                for k in i..=j.min(toks.len() - 1) {
                    scope_of[k] = cur;
                }
                i = if not_column.get(j).copied().unwrap_or(false) { j + 1 } else { name_at + 1 };
                source_next = false;
                continue;
            } else if source_next && op(Some(t), "(") {
                // A subquery or table-valued source: its alias, after the matching parenthesis.
                let close = close_of(toks, i);
                let mut j = close;
                if kw(toks.get(j), "AS") {
                    j += 1;
                }
                if let (Some(s), Some(a)) = (cur, toks.get(j).filter(|a| is_name(a) && !join_words.iter().any(|w| kw(Some(a), w)) && !clause_end.iter().any(|w| kw(Some(a), w)))) {
                    scopes[s].sources.push((None, a.text.clone()));
                }
                source_next = false;
            }
        }
        i += 1;
    }
    let src_table = |s: &(Option<String>, String)| s.0.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(table));
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if !is_name(t) || !t.text.eq_ignore_ascii_case(col) || not_column[i] || op(toks.get(i + 1), ".") || op(toks.get(i + 1), "(") || kw(i.checked_sub(1).and_then(|p| toks.get(p)), "AS") {
            continue;
        }
        let Some(mut s) = scope_of[i] else { continue };
        if i >= 2 && op(toks.get(i - 1), ".") && is_name(&toks[i - 2]) {
            // x.col: x the alias or name of a source in this scope or an outer one.
            let q = &toks[i - 2].text;
            loop {
                if let Some(src) = scopes[s].sources.iter().find(|x| x.1.eq_ignore_ascii_case(q)) {
                    if src_table(src) {
                        out.push(i);
                    }
                    break;
                }
                match scopes[s].parent {
                    Some(p) => s = p,
                    None => break,
                }
            }
            continue;
        }
        // A bare name: the nearest scope with a table that has the column.
        loop {
            let has: Vec<&(Option<String>, String)> = scopes[s].sources.iter().filter(|x| x.0.as_deref().and_then(cols_of).is_some_and(|cs| cs.iter().any(|c| c.eq_ignore_ascii_case(col)))).collect();
            if !has.is_empty() {
                if has.iter().any(|x| src_table(x)) {
                    out.push(i);
                }
                break;
            }
            match scopes[s].parent {
                Some(p) => s = p,
                None => break,
            }
        }
    }
    out
}

impl W<'_> {
    /// What ALTER TABLE refuses before it looks at the table: the schema table, a view (each
    /// form with its own message, as alter.c words it).
    pub(super) fn alter_refused(&self, name: &str, form: &str) -> Result<()> {
        let n = name.to_ascii_lowercase();
        if matches!(n.as_str(), "sqlite_master" | "sqlite_schema") {
            return Err(sql_err("table sqlite_master may not be altered"));
        }
        if matches!(n.as_str(), "sqlite_temp_master" | "sqlite_temp_schema") {
            return Err(sql_err("table sqlite_temp_master may not be altered"));
        }
        if self.db.cached_table(name).is_some() {
            return Ok(());
        }
        let view = self.db.cached_views().iter().find(|v| v.name.eq_ignore_ascii_case(name)).map(|v| v.name.clone());
        if let Some(v) = view {
            return Err(sql_err(match form {
                "rename" => format!("view {v} may not be altered"),
                "rename column" => format!("cannot rename columns of view \"{v}\""),
                "add column" => "Cannot add a column to a view".to_string(),
                _ => format!("cannot drop column from view \"{v}\""),
            }));
        }
        Ok(())
    }

    fn table_for_alter(&self, name: &str) -> Result<Table> {
        let t = self.db.cached_table(name).ok_or_else(|| sql_err(format!("no such table: {name}")))?;
        if t.name.to_ascii_lowercase().starts_with("sqlite_") {
            return Err(sql_err(format!("table {} may not be altered", t.name)));
        }
        if let Some(why) = &t.unsupported {
            return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
        }
        if self.db.schema().triggers.iter().any(|(_, tb, _)| tb.eq_ignore_ascii_case(&t.name)) {
            return Err(Error::Unsupported(format!("table {} has triggers, which ALTER TABLE would have to rewrite (a later stage)", t.name)));
        }
        Ok(t)
    }

    /// Each sqlite_schema row, given to `f` (type, name, tbl_name, sql), written back if `f`
    /// changed it.
    fn rewrite_schema(&self, f: &SchemaEdit<'_>) -> Result<()> {
        let st = self.tree(1, false);
        for (rowid, mut v) in self.schema_rows()? {
            let text = |i: usize| match v.get(i) {
                Some(Value::Text(s)) => s.clone(),
                _ => String::new(),
            };
            let sql = match v.get(4) {
                Some(Value::Text(s)) => Some(s.clone()),
                _ => None,
            };
            if let Some((name, tbl, sql)) = f(&text(0), &text(1), &text(2), sql.as_deref())? {
                v[1] = Value::Text(name);
                v[2] = Value::Text(tbl);
                v[4] = sql.map_or(Value::Null, Value::Text);
                st.insert_row(rowid, &self.encode(&v))?;
            }
        }
        Ok(())
    }

    /// ALTER TABLE old RENAME TO new.
    pub(super) fn rename_table(&self, old: &str, new: &str) -> Result<usize> {
        self.alter_refused(old, "rename")?;
        let t = self.table_for_alter(old)?;
        if new.to_ascii_lowercase().starts_with("sqlite_") {
            return Err(sql_err(format!("object name reserved for internal use: {new}")));
        }
        let s = self.db.schema();
        if !new.eq_ignore_ascii_case(&t.name) && (s.tables.iter().any(|x| x.name.eq_ignore_ascii_case(new)) || s.indexes.iter().any(|x| x.name.eq_ignore_ascii_case(new)) || s.views.iter().any(|x| x.name.eq_ignore_ascii_case(new))) {
            return Err(sql_err(format!("there is already another table or index with this name: {new}")));
        }
        let old = t.name.clone();
        let auto = format!("sqlite_autoindex_{}_", old.to_ascii_lowercase());
        self.rewrite_schema(&|kind, name, tbl, sql| {
            let Some(sql) = sql else {
                // SQLite's own index for a UNIQUE / PRIMARY KEY: renamed with its table.
                if kind == "index" && tbl.eq_ignore_ascii_case(&old) {
                    let n = if name.to_ascii_lowercase().starts_with(&auto) { format!("sqlite_autoindex_{new}_{}", &name[auto.len()..]) } else { name.to_string() };
                    return Ok(Some((n, new.to_string(), None)));
                }
                return Ok(None);
            };
            let toks = tokenize(sql)?;
            let mut at = Vec::new();
            match kind {
                "table" => {
                    if tbl.eq_ignore_ascii_case(&old) {
                        at.extend(own_name(&toks));
                    }
                    for i in 0..toks.len() {
                        if kw(toks.get(i), "REFERENCES") {
                            if let Some((n, _)) = references_at(&toks, i) {
                                if toks[n].text.eq_ignore_ascii_case(&old) {
                                    at.push(n);
                                }
                            }
                        }
                    }
                }
                "index" if tbl.eq_ignore_ascii_case(&old) => {
                    if let Some(on) = toks.iter().position(|x| kw(Some(x), "ON")) {
                        let n = if op(toks.get(on + 2), ".") { on + 3 } else { on + 1 };
                        if toks.get(n).is_some_and(is_name) {
                            at.push(n);
                        }
                    }
                }
                "view" => at.extend(view_table_refs(&toks, &old)),
                _ => {}
            }
            let me = tbl.eq_ignore_ascii_case(&old);
            if at.is_empty() && !me {
                return Ok(None);
            }
            let name = if kind == "table" && me { new.to_string() } else { name.to_string() };
            let tbl = if me { new.to_string() } else { tbl.to_string() };
            Ok(Some((name, tbl, Some(replace(sql, &toks, &at, new, false)))))
        })?;
        // AUTOINCREMENT's counter follows the table.
        if let Some(seq) = self.db.schema_for(self.db.table_rc(&old).is_some_and(|t| t.temp)).tables.iter().find(|t| t.name.eq_ignore_ascii_case("sqlite_sequence")).map(|t| (**t).clone()) {
            let st = self.tree(seq.root, false);
            let mut rows = Vec::new();
            for e in Scan::new(self.pager(), self.usable, seq.root, false) {
                let e = e?;
                rows.push((e.rowid, record::decode(&e.payload, self.enc)?));
            }
            for (rowid, mut v) in rows {
                if matches!(v.first(), Some(Value::Text(x)) if x.eq_ignore_ascii_case(&old)) {
                    v[0] = Value::Text(new.to_string());
                    st.insert_row(rowid, &self.encode(&v))?;
                }
            }
        }
        self.schema_changed()?;
        Ok(0)
    }

    /// ALTER TABLE t RENAME [COLUMN] old TO new.
    pub(super) fn rename_column(&self, table: &str, old: &str, new: &str, new_quoted: bool) -> Result<usize> {
        self.alter_refused(table, "rename column")?;
        let t = self.table_for_alter(table)?;
        let col = t.columns.iter().find(|c| c.name.eq_ignore_ascii_case(old)).ok_or_else(|| sql_err(format!("no such column: \"{old}\"")))?;
        let old = col.name.clone();
        if t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(new) && !c.name.eq_ignore_ascii_case(&old)) {
            return Err(sql_err(format!("error in table {} after rename: duplicate column name: {new}", t.name)));
        }
        let tname = t.name.clone();
        let is_me = |x: &str| x.eq_ignore_ascii_case(&tname);
        self.rewrite_schema(&|kind, name, tbl, sql| {
            let Some(sql) = sql else { return Ok(None) };
            let toks = tokenize(sql)?;
            let named = |i: usize| is_name(&toks[i]) && toks[i].text.eq_ignore_ascii_case(&old);
            let mut at = Vec::new();
            match kind {
                "table" => {
                    // REFERENCES <this table>(cols): from any table.
                    for i in 0..toks.len() {
                        if kw(toks.get(i), "REFERENCES") {
                            if let Some((n, cols)) = references_at(&toks, i) {
                                if is_me(&toks[n].text) {
                                    at.extend(cols.into_iter().filter(|&k| named(k)));
                                }
                            }
                        }
                    }
                    if is_me(tbl) {
                        let (_, _, items) = items(&toks);
                        for (a, b) in items {
                            let constraint = ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].iter().any(|w| kw(toks.get(a), w));
                            // Inside the item, skipping REFERENCES clauses (done above).
                            let mut i = a;
                            while i < b {
                                if kw(toks.get(i), "REFERENCES") {
                                    i = references_at(&toks, i).map_or(i + 1, |(n, cols)| cols.last().map_or(n, |&c| c + 1) + 1);
                                    continue;
                                }
                                if kw(toks.get(i), "COLLATE") {
                                    i += 2;
                                    continue;
                                }
                                // A column's own name, then only inside parentheses (CHECK,
                                // GENERATED AS, DEFAULT (...)): its type isn't a column.
                                let inside = (a..i).filter(|&k| op(toks.get(k), "(")).count() > (a..i).filter(|&k| op(toks.get(k), ")")).count();
                                if named(i) && ((i == a && !constraint) || inside) {
                                    at.push(i);
                                }
                                i += 1;
                            }
                        }
                    }
                }
                "index" if is_me(tbl) => {
                    if let Some(on) = toks.iter().position(|x| kw(Some(x), "ON")) {
                        for i in on + 2..toks.len() {
                            if named(i) && !kw(toks.get(i.wrapping_sub(1)), "COLLATE") {
                                at.push(i);
                            }
                        }
                    }
                }
                "view" if !view_table_refs(&toks, &tname).is_empty() => {
                    let cols_of = |n: &str| self.db.table_rc(n).map(|t| t.columns.iter().map(|c| c.name.clone()).collect());
                    at.extend(view_column_refs(&toks, &tname, &old, &cols_of));
                }
                _ => {}
            }
            if at.is_empty() {
                return Ok(None);
            }
            Ok(Some((name.to_string(), tbl.to_string(), Some(replace(sql, &toks, &at, new, !new_quoted)))))
        })?;
        self.schema_changed()?;
        Ok(0)
    }

    /// ALTER TABLE t DROP [COLUMN] c.
    pub(super) fn drop_column(&self, table: &str, column: &str) -> Result<usize> {
        self.alter_refused(table, "drop column")?;
        let t = self.table_for_alter(table)?;
        if t.without_rowid {
            return Err(Error::Unsupported(format!("DROP COLUMN on WITHOUT ROWID table {} (a later stage)", t.name)));
        }
        let ci = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(column)).ok_or_else(|| sql_err(format!("no such column: \"{column}\"")))?;
        let c = t.columns[ci].name.clone();
        let refused = |why: &str| Err(sql_err(format!("cannot drop {why} column: \"{c}\"")));
        if t.columns[ci].primary_key {
            return refused("PRIMARY KEY");
        }
        if t.uniques.iter().any(|u| u.iter().any(|n| n.eq_ignore_ascii_case(&c))) {
            return refused("UNIQUE");
        }
        if t.columns.len() == 1 {
            return Err(sql_err(format!("cannot drop column \"{c}\": no other columns exist")));
        }
        let s = self.db.schema();
        for ix in s.indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name)) {
            let uses = match (&ix.columns, &ix.sql) {
                (Some(cols), _) if !ix.partial => cols.iter().any(|x| x.name.eq_ignore_ascii_case(&c)),
                (_, Some(sql)) => tokenize(sql)?.iter().any(|x| is_name(x) && x.text.eq_ignore_ascii_case(&c)),
                _ => false,
            };
            if uses {
                return Err(sql_err(format!("error in index {} after drop column: no such column: {c}", ix.name)));
            }
        }
        let toks = tokenize(&t.sql)?;
        let (_, _, its) = items(&toks);
        let mut cut = None;
        for (k, &(a, b)) in its.iter().enumerate() {
            let constraint = ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].iter().any(|w| kw(toks.get(a), w));
            let mentions = (a..b).any(|i| is_name(&toks[i]) && toks[i].text.eq_ignore_ascii_case(&c));
            if constraint && mentions {
                let fk = kw(toks.get(a), "FOREIGN") || (kw(toks.get(a), "CONSTRAINT") && kw(toks.get(a + 2), "FOREIGN"));
                return Err(sql_err(if fk {
                    format!("error in table {} after drop column: unknown column \"{c}\" in foreign key definition", t.name)
                } else {
                    format!("error in table {} after drop column: no such column: {c}", t.name)
                }));
            }
            if !constraint && is_name(&toks[a]) && toks[a].text.eq_ignore_ascii_case(&c) {
                // As SQLite's dropColumnFunc cuts it: from the column's name to the next column's
                // name; the last column from the comma before it to the end of the columns (the
                // comma before the table's constraints, or the closing parenthesis).
                let next_column = its.get(k + 1).filter(|&&(n, _)| !["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].iter().any(|w| kw(toks.get(n), w)));
                cut = Some(match next_column {
                    Some(&(n, _)) => (toks[a].start, toks[n].start),
                    None if k > 0 => (toks[its[k - 1].1].start, toks[b].start),
                    None => (toks[a].start, toks[b].start),
                });
            } else if !constraint && (a + 1..b).any(|i| is_name(&toks[i]) && toks[i].text.eq_ignore_ascii_case(&c) && (a..i).any(|k| op(toks.get(k), "("))) {
                // Another column's CHECK or generated value names it.
                return Err(sql_err(format!("error in table {} after drop column: no such column: {c}", t.name)));
            }
        }
        for v in &s.views {
            let vt = tokenize(&v.sql)?;
            if !view_table_refs(&vt, &t.name).is_empty() && vt.iter().any(|x| is_name(x) && x.text.eq_ignore_ascii_case(&c)) {
                return Err(sql_err(format!("error in view {} after drop column: no such column: {c}", v.name)));
            }
        }
        let (from, to) = cut.ok_or_else(|| sql_err(format!("no such column: \"{c}\"")))?;
        let new_sql = format!("{}{}", &t.sql[..from], &t.sql[to..]);
        let nt = schema::table(t.name.clone(), t.root, new_sql.clone());
        if nt.unsupported.is_some() || nt.columns.len() + 1 != t.columns.len() {
            return Err(Error::Unsupported(format!("DROP COLUMN {c}: the table's CREATE TABLE couldn't be rewritten")));
        }
        // Every row again, without the column's value.
        let rowids: Vec<i64> = Scan::new(self.pager(), self.usable, t.root, false).map(|e| e.map(|e| e.rowid)).collect::<Result<_>>()?;
        let tree = self.tree(t.root, false);
        for rowid in rowids {
            let Some(mut vals) = self.read_row(&t, rowid)? else { continue };
            vals.remove(ci);
            let (cell, at) = self.record_cell(&nt, &vals, rowid);
            tree.insert_row_encoded(rowid, cell, at)?;
        }
        let tname = t.name.clone();
        self.rewrite_schema(&|kind, name, tbl, _| Ok((kind == "table" && tbl.eq_ignore_ascii_case(&tname)).then(|| (name.to_string(), tbl.to_string(), Some(new_sql.clone())))))?;
        self.schema_changed()?;
        Ok(0)
    }
}
