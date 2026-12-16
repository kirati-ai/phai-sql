//! Tokens into a statement, following the grammar of sqlite.org/lang.html, with the MySQL forms
//! Thai PHP programmers write (backquotes, `LIMIT a, b`, `SHOW TABLES`, `DESCRIBE t`, `<=>`).

use super::ast::*;
use super::lexer::{tokenize, Token, K};
use crate::error::{Error, Result};
use crate::value::Value;

/// Words that can't be a name or an alias without AS. The keywords parse.y lets fall back to
/// a name where its grammar has no use for them (%fallback ID: OFFSET, ASC, DESC, END, NULLS,
/// LIKE, GLOB and the rest) are not here: the places that give them their meaning (ORDER BY's
/// DESC, CASE's END, LIMIT's OFFSET, LIKE after an expression) look for them first.
const RESERVED: &[&str] = &[
    "FROM", "WHERE", "GROUP", "HAVING", "ORDER", "LIMIT", "UNION", "INTERSECT", "EXCEPT", "ON", "USING", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "CROSS", "NATURAL", "OUTER", "AS", "AND", "OR", "NOT",
    "IS", "IN", "BETWEEN", "ESCAPE", "COLLATE", "SELECT", "VALUES", "WINDOW", "CASE", "WHEN", "THEN", "ELSE", "ISNULL", "NOTNULL", "INDEXED",
    "RETURNING",
];

/// SQLite's limits that the parser checks (sqliteLimit.h of SQLite 3.54.1; tests/limits.rs).
/// SQLITE_MAX_COLUMN: columns of a table, an index, a result, an UPDATE's SET list; terms of an
/// ORDER BY or a GROUP BY.
pub(crate) const MAX_COLUMN: usize = 2000;
/// SQLITE_MAX_COMPOUND_SELECT: the SELECTs joined by UNION, INTERSECT and EXCEPT.
const MAX_COMPOUND_SELECT: usize = 500;
/// SQLITE_MAX_FUNCTION_ARG: a function call's arguments.
const MAX_FUNCTION_ARG: usize = 1000;
/// SQLITE_MAX_VARIABLE_NUMBER: the highest parameter number.
pub(crate) const MAX_VARIABLE_NUMBER: usize = 32766;

pub fn parse(sql: &str) -> Result<Stmt> {
    let mut p = Parser { sql, toks: tokenize(sql)?, pos: 0, params: 0, named: Vec::new(), windows: Vec::new(), nest: 0, depth: 0, qualified: Vec::new() };
    let stmt = p.statement()?;
    while p.eat_op(";") {}
    if p.peek().k != K::End {
        return Err(p.syntax());
    }
    Ok(stmt)
}

/// A trigger's definition from its CREATE TRIGGER text (as sqlite_schema keeps it).
pub(crate) fn trigger_def(sql: &str) -> Result<TriggerDef> {
    let mut p = Parser { sql, toks: tokenize(sql)?, pos: 0, params: 0, named: Vec::new(), windows: Vec::new(), nest: 0, depth: 0, qualified: Vec::new() };
    p.expect_kw("CREATE")?;
    if !p.eat_kw("TEMP") {
        p.eat_kw("TEMPORARY");
    }
    p.expect_kw("TRIGGER")?;
    if p.eat_kw("IF") {
        p.expect_kw("NOT")?;
        p.expect_kw("EXISTS")?;
    }
    p.trigger_rest()
}

/// Every statement in `sql`, separated by `;`.
pub fn parse_all(sql: &str) -> Result<Vec<Stmt>> {
    let mut p = Parser { sql, toks: tokenize(sql)?, pos: 0, params: 0, named: Vec::new(), windows: Vec::new(), nest: 0, depth: 0, qualified: Vec::new() };
    let mut out = Vec::new();
    loop {
        while p.eat_op(";") {}
        if p.peek().k == K::End {
            return Ok(out);
        }
        out.push(p.statement()?);
        if !p.is_op(";") && p.peek().k != K::End {
            return Err(p.syntax());
        }
    }
}

/// Each statement's own text in `sql`, in order, as `sqlite3_prepare`'s tail walks a script: split
/// at the `;` that end statements, not at those in a string or a trigger's `BEGIN ... END`. The
/// whole script is parsed first, so a syntax error anywhere fails it all.
pub fn statement_texts(sql: &str) -> Result<Vec<&str>> {
    let mut p = Parser { sql, toks: tokenize(sql)?, pos: 0, params: 0, named: Vec::new(), windows: Vec::new(), nest: 0, depth: 0, qualified: Vec::new() };
    let mut out = Vec::new();
    loop {
        while p.eat_op(";") {}
        if p.peek().k == K::End {
            return Ok(out);
        }
        let start = p.peek().start;
        p.statement()?;
        let end = if p.pos > 0 { p.toks[p.pos - 1].end } else { start };
        out.push(&sql[start..end]);
        if !p.is_op(";") && p.peek().k != K::End {
            return Err(p.syntax());
        }
    }
}

struct Parser<'a> {
    /// The last core's named windows (WINDOW w AS ...), for its SELECT's ORDER BY.
    windows: Vec<(String, WindowSpec)>,
    /// The tables named with their schema (main.t), which no WITH name stands for.
    qualified: Vec<String>,
    sql: &'a str,
    toks: Vec<Token>,
    pos: usize,
    /// Parameters numbered so far.
    params: usize,
    named: Vec<(String, usize)>,
    /// How many expressions are being parsed one inside another: the tree's height is checked at
    /// the outermost, against the stack left there.
    nest: usize,
    /// How many expressions deep the parser is now (parentheses, arguments, subqueries).
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.toks[self.pos]
    }

    fn peek_at(&self, n: usize) -> &Token {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)]
    }

    fn next(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if t.k != K::End {
            self.pos += 1;
        }
        t
    }

    fn syntax(&self) -> Error {
        let t = self.peek();
        if t.k == K::End {
            Error::Sql("incomplete input".into())
        } else {
            Error::Sql(format!("near \"{}\": syntax error", &self.sql[t.start..t.end]))
        }
    }

    fn is_kw(&self, kw: &str) -> bool {
        let t = self.peek();
        t.k == K::Word && t.text.eq_ignore_ascii_case(kw)
    }

    fn is_kw_at(&self, n: usize, kw: &str) -> bool {
        let t = self.peek_at(n);
        t.k == K::Word && t.text.eq_ignore_ascii_case(kw)
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.is_kw(kw) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<()> {
        if self.eat_kw(kw) {
            Ok(())
        } else {
            Err(self.syntax())
        }
    }

    fn is_op(&self, op: &str) -> bool {
        let t = self.peek();
        t.k == K::Op && t.text == op
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_op(&mut self, op: &str) -> Result<()> {
        if self.eat_op(op) {
            Ok(())
        } else {
            Err(self.syntax())
        }
    }

    fn reserved(&self) -> bool {
        let t = self.peek();
        t.k == K::Word && RESERVED.iter().any(|r| t.text.eq_ignore_ascii_case(r))
    }

    /// A name: a bare word that isn't reserved, a quoted name, or a string.
    fn name(&mut self) -> Result<String> {
        let t = self.peek();
        match t.k {
            K::Word if !self.reserved() => Ok(self.next().text),
            K::Quoted | K::Str => Ok(self.next().text),
            _ => Err(self.syntax()),
        }
    }

    fn statement(&mut self) -> Result<Stmt> {
        if self.is_kw("WITH") {
            // parse.y's cmd ::= with insert / update / delete, or a SELECT's own WITH.
            let q0 = self.qualified.len();
            let with = self.with_clause()?;
            let mut st = if self.is_kw("INSERT") || self.is_kw("REPLACE") {
                self.insert()?
            } else if self.eat_kw("UPDATE") {
                self.update()?
            } else if self.eat_kw("DELETE") {
                self.delete()?
            } else {
                return Ok(Stmt::Select(self.select_tail(with, q0)?));
            };
            self.no_qualified_cte(&with, q0)?;
            if let Stmt::Insert { with: w, .. } | Stmt::Update { with: w, .. } | Stmt::Delete { with: w, .. } = &mut st {
                *w = with;
            }
            return Ok(st);
        }
        if self.is_kw("SELECT") || self.is_kw("VALUES") {
            return Ok(Stmt::Select(self.select()?));
        }
        if self.is_kw("SHOW") {
            self.pos += 1;
            if self.eat_kw("TABLES") {
                return Ok(Stmt::ShowTables);
            }
            self.eat_kw("FULL");
            if self.eat_kw("COLUMNS") || self.eat_kw("FIELDS") {
                if !self.eat_kw("FROM") {
                    self.expect_kw("IN")?;
                }
                return Ok(Stmt::ShowColumns(self.name()?));
            }
            return Err(self.syntax());
        }
        if self.is_kw("DESCRIBE") || (self.is_kw("DESC") && matches!(self.peek_at(1).k, K::Word | K::Quoted)) {
            self.pos += 1;
            return Ok(Stmt::ShowColumns(self.name()?));
        }
        if self.is_kw("INSERT") || self.is_kw("REPLACE") {
            return self.insert();
        }
        if self.eat_kw("UPDATE") {
            return self.update();
        }
        if self.eat_kw("DELETE") {
            return self.delete();
        }
        if self.is_kw("CREATE") {
            return self.create();
        }
        if self.eat_kw("DROP") {
            let kind = if self.eat_kw("TABLE") {
                DropKind::Table
            } else if self.eat_kw("INDEX") {
                DropKind::Index
            } else if self.eat_kw("VIEW") {
                DropKind::View
            } else if self.eat_kw("TRIGGER") {
                DropKind::Trigger
            } else {
                return Err(self.syntax());
            };
            let if_exists = self.eat_kw("IF");
            if if_exists {
                self.expect_kw("EXISTS")?;
            }
            let name = self.target_name()?;
            return Ok(Stmt::Drop { kind, name, if_exists });
        }
        if self.eat_kw("ALTER") {
            self.expect_kw("TABLE")?;
            let table = self.target_name()?;
            if self.eat_kw("ADD") {
                self.eat_kw("COLUMN");
                // parse.y's `ADD COLUMN columnname carglist`: read by the CREATE TABLE column
                // grammar (its syntax errors as SQLite's), kept as written.
                let start = self.peek().start;
                self.column_def()?;
                let end = self.toks[self.pos.saturating_sub(1)].end;
                return Ok(Stmt::AddColumn { table, column: self.sql[start..end].trim().to_string() });
            }
            if self.eat_kw("RENAME") {
                if self.eat_kw("TO") {
                    return Ok(Stmt::RenameTable { table, to: self.name()? });
                }
                self.eat_kw("COLUMN");
                let from = self.name()?;
                self.expect_kw("TO")?;
                let to_quoted = self.peek().k == K::Quoted;
                return Ok(Stmt::RenameColumn { table, from, to: self.name()?, to_quoted });
            }
            if self.eat_kw("DROP") {
                self.eat_kw("COLUMN");
                return Ok(Stmt::DropColumn { table, column: self.name()? });
            }
            return Err(self.syntax());
        }
        if self.eat_kw("BEGIN") {
            if !(self.eat_kw("DEFERRED") || self.eat_kw("IMMEDIATE")) {
                self.eat_kw("EXCLUSIVE");
            }
            self.eat_kw("TRANSACTION");
            return Ok(Stmt::Begin);
        }
        if self.eat_kw("COMMIT") || self.eat_kw("END") {
            self.eat_kw("TRANSACTION");
            return Ok(Stmt::Commit);
        }
        if self.eat_kw("ROLLBACK") {
            self.eat_kw("TRANSACTION");
            if self.eat_kw("TO") {
                self.eat_kw("SAVEPOINT");
                return Ok(Stmt::RollbackTo(self.name()?));
            }
            return Ok(Stmt::Rollback);
        }
        if self.eat_kw("VACUUM") {
            if self.peek().k == K::Word && !self.is_kw("INTO") {
                let schema = self.name()?;
                if !schema.eq_ignore_ascii_case("main") {
                    return Err(Error::Sql(format!("unknown database {schema}")));
                }
            }
            let into = if self.eat_kw("INTO") {
                let t = self.next();
                if t.k != K::Str {
                    return Err(Error::Unsupported("VACUUM INTO an expression (give the file name as a string)".into()));
                }
                Some(t.text)
            } else {
                None
            };
            return Ok(Stmt::Vacuum(into));
        }
        if self.eat_kw("SAVEPOINT") {
            return Ok(Stmt::Savepoint(self.name()?));
        }
        if self.eat_kw("RELEASE") {
            self.eat_kw("SAVEPOINT");
            return Ok(Stmt::Release(self.name()?));
        }
        if self.eat_kw("PRAGMA") {
            let mut name = self.name()?;
            let mut schema = None;
            if self.eat_op(".") {
                // Which databases there are is known when it runs (ATTACH may come first).
                schema = Some(name);
                name = self.name()?;
            }
            let value = if self.eat_op("=") {
                Some(self.pragma_value()?)
            } else if self.eat_op("(") {
                let v = self.pragma_value()?;
                self.expect_op(")")?;
                Some(v)
            } else {
                None
            };
            return Ok(Stmt::Pragma { schema, name: name.to_ascii_lowercase(), value });
        }
        if self.eat_kw("REINDEX") {
            let name = if self.peek().k == K::End || self.is_op(";") { None } else { Some(self.table_name()?) };
            return Ok(Stmt::Reindex(name));
        }
        if self.eat_kw("ANALYZE") {
            if self.peek().k == K::End || self.is_op(";") {
                return Ok(Stmt::Analyze { schema: None, name: None });
            }
            let first = self.name()?;
            if self.eat_op(".") {
                let second = self.name()?;
                return Ok(Stmt::Analyze { schema: Some(first), name: Some(second) });
            }
            return Ok(Stmt::Analyze { schema: None, name: Some(first) });
        }
        if self.eat_kw("ATTACH") {
            self.eat_kw("DATABASE");
            let file = self.attach_expr()?;
            if !self.eat_kw("AS") {
                return Err(self.syntax());
            }
            let name = self.attach_expr()?;
            let key = if self.eat_kw("KEY") { Some(self.attach_expr()?) } else { None };
            return Ok(Stmt::Attach { file, name, key });
        }
        if self.eat_kw("DETACH") {
            self.eat_kw("DATABASE");
            return Ok(Stmt::Detach(self.attach_expr()?));
        }
        Err(self.syntax())
    }

    /// A pragma's value: a word (reserved ones too, as in `journal_mode = DELETE`), a quoted
    /// name or string, or a number with its sign.
    fn pragma_value(&mut self) -> Result<String> {
        let sign = if self.eat_op("-") { "-" } else { self.eat_op("+"); "" };
        let t = self.peek();
        match t.k {
            K::Num => Ok(format!("{sign}{}", self.next().text)),
            K::Word | K::Quoted | K::Str if sign.is_empty() => Ok(self.next().text),
            _ => Err(self.syntax()),
        }
    }

    /// Moves to the end of this statement (a `;` outside parentheses, or the end), giving the
    /// byte offset where its last token ends.
    fn skip_statement(&mut self) -> usize {
        let mut depth = 0i32;
        let mut end = self.peek().start;
        while self.peek().k != K::End {
            if depth == 0 && self.is_op(";") {
                break;
            }
            if self.is_op("(") {
                depth += 1;
            } else if self.is_op(")") {
                depth -= 1;
            }
            end = self.peek().end;
            self.pos += 1;
        }
        end
    }

    /// An ATTACH or DETACH argument: an expression, a bare name standing for its own text, as
    /// SQLite's resolveAttachExpr turns TK_ID into a string.
    fn attach_expr(&mut self) -> Result<Expr> {
        let e = self.expr()?;
        Ok(match e {
            Expr::Col { table: None, name, .. } => Expr::Lit(Value::Text(name)),
            e => e,
        })
    }

    /// A table's name, with an optional `main.` before it.
    fn is_op_at(&self, k: usize, op: &str) -> bool {
        self.toks.get(self.pos + k).is_some_and(|t| t.k == K::Op && t.text == op)
    }

    /// The table (or index, view, trigger) a change names: `main.t` and `temp.t` kept with their
    /// schema too, for the statement to decide when it runs which table that is
    /// (dml::resolve_qualified: main's `t` even when a TEMP `t` hides it).
    fn target_name(&mut self) -> Result<String> {
        let first = self.name()?;
        if self.eat_op(".") {
            let second = self.name()?;
            return Ok(schema_qualified(&first, &second));
        }
        Ok(first)
    }

    fn table_name(&mut self) -> Result<String> {
        let first = self.name()?;
        if self.eat_op(".") {
            // main.x and temp.x: a TEMP table is found first anyway (as SQLite looks). Another
            // database's name is kept with the name (ast::schema_qualified), for the statement
            // to answer when it runs (dml::qualified_target).
            let second = self.name()?;
            if !first.eq_ignore_ascii_case("main") && !first.eq_ignore_ascii_case("temp") {
                return Ok(schema_qualified(&first, &second));
            }
            return Ok(second);
        }
        Ok(first)
    }

    fn conflict(&mut self) -> Result<Conflict> {
        if !self.eat_kw("OR") {
            return Ok(Conflict::Default);
        }
        Ok(if self.eat_kw("REPLACE") {
            Conflict::Replace
        } else if self.eat_kw("IGNORE") {
            Conflict::Ignore
        } else if self.eat_kw("FAIL") {
            Conflict::Fail
        } else if self.eat_kw("ROLLBACK") {
            Conflict::Rollback
        } else {
            self.expect_kw("ABORT")?;
            Conflict::Abort
        })
    }

    /// `RETURNING expr, ...`: its text, to the end of the statement (worked out later on each
    /// row changed, as a SELECT over that row).
    fn returning(&mut self) -> Option<String> {
        if !self.eat_kw("RETURNING") {
            return None;
        }
        let start = self.peek().start;
        let end = self.skip_statement();
        Some(self.sql[start..end.max(start)].to_string())
    }

    /// `SET a = x, b = y` (after SET).
    /// At an index's `(`: how many columns its list names (the commas outside any parentheses),
    /// the place left as it was.
    fn index_columns(&self) -> usize {
        let (mut depth, mut n) = (0usize, 0usize);
        for t in &self.toks[self.pos..] {
            match (&t.k, t.text.as_str()) {
                (K::End, _) => break,
                (K::Op, "(") => {
                    depth += 1;
                    if depth == 1 {
                        n = 1;
                    }
                }
                (K::Op, ")") => {
                    if depth <= 1 {
                        break;
                    }
                    depth -= 1;
                }
                (K::Op, ",") if depth == 1 => n += 1,
                _ => {}
            }
        }
        n
    }

    fn sets(&mut self) -> Result<Vec<(String, Expr)>> {
        let mut sets = Vec::new();
        loop {
            if self.eat_op("(") {
                // SET (a, b) = (x, y) or = (SELECT ...): each column its part.
                let mut cols = Vec::new();
                loop {
                    cols.push(self.name()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op(")")?;
                self.expect_op("=")?;
                let e = self.expr()?;
                let got = if let Expr::Row(p) = &e { p.len() } else { cols.len() };
                if got != cols.len() {
                    return Err(Error::Sql(format!("{} columns assigned {got} values", cols.len())));
                }
                let parts = row_parts(e, cols.len())?;
                sets.extend(cols.into_iter().zip(parts));
            } else {
                let col = self.name()?;
                self.expect_op("=")?;
                sets.push((col, self.expr()?));
            }
            if !self.eat_op(",") {
                if sets.len() > MAX_COLUMN {
                    return Err(Error::Sql("too many columns in set list".into()));
                }
                return Ok(sets);
            }
        }
    }

    /// UPDATE (the keyword read) ...
    fn update(&mut self) -> Result<Stmt> {
        let conflict = self.conflict()?;
        let table = self.target_name()?;
        self.no_dml_alias("UPDATE")?;
        self.expect_kw("SET")?;
        let sets = self.sets()?;
        let from = if self.eat_kw("FROM") { Some(self.from()?) } else { None };
        let filter = if self.eat_kw("WHERE") { Some(self.expr()?) } else { None };
        let returning = self.returning();
        Ok(Stmt::Update { with: Vec::new(), conflict, table, sets, from, filter, returning })
    }

    /// DELETE (the keyword read) FROM ...
    fn delete(&mut self) -> Result<Stmt> {
        self.expect_kw("FROM")?;
        let table = self.target_name()?;
        self.no_dml_alias("DELETE")?;
        let filter = if self.eat_kw("WHERE") { Some(self.expr()?) } else { None };
        let returning = self.returning();
        Ok(Stmt::Delete { with: Vec::new(), table, filter, returning })
    }

    fn insert(&mut self) -> Result<Stmt> {
        let conflict = if self.eat_kw("REPLACE") {
            Conflict::Replace
        } else {
            self.expect_kw("INSERT")?;
            self.conflict()?
        };
        self.expect_kw("INTO")?;
        let table = self.target_name()?;
        let alias = if self.eat_kw("AS") { Some(self.name()?) } else { None };
        let mut columns = Vec::new();
        if self.eat_op("(") {
            loop {
                columns.push(self.name()?);
                if !self.eat_op(",") {
                    break;
                }
            }
            self.expect_op(")")?;
        }
        let source = if self.eat_kw("DEFAULT") {
            self.expect_kw("VALUES")?;
            InsertSource::Defaults
        } else {
            InsertSource::Select(self.select()?)
        };
        let mut upsert = Vec::new();
        while self.eat_kw("ON") {
            self.expect_kw("CONFLICT")?;
            let mut target = Vec::new();
            let mut colls = Vec::new();
            if self.eat_op("(") {
                loop {
                    target.push(self.name()?);
                    // ASC / DESC on a target column change nothing; COLLATE must be the index's.
                    colls.push(if self.eat_kw("COLLATE") { Some(self.name()?) } else { None });
                    if !self.eat_kw("ASC") {
                        self.eat_kw("DESC");
                    }
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op(")")?;
                if self.is_kw("WHERE") {
                    return Err(Error::Unsupported("ON CONFLICT (...) WHERE (partial indexes, a later stage)".into()));
                }
            }
            self.expect_kw("DO")?;
            let update = if self.eat_kw("NOTHING") {
                None
            } else {
                self.expect_kw("UPDATE")?;
                self.expect_kw("SET")?;
                let sets = self.sets()?;
                let filter = if self.eat_kw("WHERE") { Some(self.expr()?) } else { None };
                Some((sets, filter))
            };
            // An ON CONFLICT clause without a target is the last (parse.y's upsert).
            let last = target.is_empty();
            upsert.push(Upsert { target, colls, update });
            if last && self.is_kw("ON") {
                return Err(self.syntax());
            }
        }
        let returning = self.returning();
        Ok(Stmt::Insert { with: Vec::new(), conflict, table, alias, columns, source, upsert, returning })
    }

    fn create(&mut self) -> Result<Stmt> {
        self.expect_kw("CREATE")?;
        let mut temp = self.eat_kw("TEMP") || self.eat_kw("TEMPORARY");
        let unique = self.eat_kw("UNIQUE");
        let what = if self.eat_kw("TABLE") {
            "TABLE"
        } else if self.eat_kw("INDEX") {
            "INDEX"
        } else if self.eat_kw("VIEW") && !unique {
            "VIEW"
        } else if self.eat_kw("TRIGGER") && !unique {
            return self.create_trigger(temp);
        } else if self.is_kw("VIRTUAL") {
            let w = self.next().text.to_ascii_uppercase();
            self.skip_statement();
            return Ok(Stmt::Other(format!("CREATE {w}")));
        } else {
            return Err(self.syntax());
        };
        let if_not_exists = self.eat_kw("IF");
        if if_not_exists {
            self.expect_kw("NOT")?;
            self.expect_kw("EXISTS")?;
        }
        // `temp.name` makes it TEMP too.
        if self.peek().k == K::Word && self.peek().text.eq_ignore_ascii_case("temp") && self.is_op_at(1, ".") {
            temp = true;
            self.pos += 2;
        }
        // `main.name`: sqlite_schema keeps the text from the name on, without the schema
        // (SQLite's sNameToken). A TEMP table or view can't be put in main.
        let qualified = matches!(self.peek().k, K::Word | K::Quoted | K::Str) && self.is_op_at(1, ".");
        if qualified && temp && what != "INDEX" && self.peek().text.eq_ignore_ascii_case("main") {
            return Err(Error::Sql("temporary table name must be unqualified".into()));
        }
        let start = if qualified { self.peek_at(2).start } else { self.peek().start };
        let name = self.table_name()?;
        match what {
            "TABLE" => {
                if self.eat_kw("AS") {
                    let select = Box::new(self.select()?);
                    return Ok(Stmt::CreateTableAs { name, if_not_exists, select, temp });
                }
                let end = self.skip_statement();
                Ok(Stmt::CreateTable { name, if_not_exists, sql: format!("CREATE TABLE {}", &self.sql[start..end]), temp })
            }
            "INDEX" => {
                self.expect_kw("ON")?;
                let table = self.table_name()?;
                if self.index_columns() > MAX_COLUMN {
                    return Err(Error::Sql("too many columns in index".into()));
                }
                let end = self.skip_statement();
                let u = if unique { "UNIQUE " } else { "" };
                Ok(Stmt::CreateIndex { name, table, unique, if_not_exists, sql: format!("CREATE {u}INDEX {}", &self.sql[start..end]) })
            }
            _ => {
                let from = self.pos;
                let end = self.skip_statement();
                // sqlite3CreateView: a view holds no parameter.
                if self.toks[from..self.pos].iter().any(|t| t.k == K::Param) {
                    return Err(Error::Sql("parameters are not allowed in views".into()));
                }
                let sql = format!("CREATE VIEW {}", &self.sql[start..end]);
                parse_view(&sql)?;
                Ok(Stmt::CreateView { name, if_not_exists, sql, temp })
            }
        }
    }

    /// After CREATE [TEMP] TRIGGER.
    fn create_trigger(&mut self, mut temp: bool) -> Result<Stmt> {
        let if_not_exists = self.eat_kw("IF");
        if if_not_exists {
            self.expect_kw("NOT")?;
            self.expect_kw("EXISTS")?;
        }
        if self.peek().k == K::Word && self.peek().text.eq_ignore_ascii_case("temp") && self.is_op_at(1, ".") {
            temp = true;
        }
        let qualified = matches!(self.peek().k, K::Word | K::Quoted | K::Str) && self.is_op_at(1, ".");
        if qualified && temp && self.peek().text.eq_ignore_ascii_case("main") {
            return Err(Error::Sql("temporary trigger may not have qualified name".into()));
        }
        // Kept as SQLite keeps it: "CREATE TRIGGER " and the text from the name (after any
        // schema) to END.
        let start = if qualified { self.peek_at(2).start } else { self.peek().start };
        let def = self.trigger_rest()?;
        let end = self.toks[self.pos - 1].end;
        Ok(Stmt::CreateTrigger { def, if_not_exists, sql: format!("CREATE TRIGGER {}", &self.sql[start..end]), temp })
    }

    /// A trigger from its name to END.
    fn trigger_rest(&mut self) -> Result<TriggerDef> {
        let name = self.table_name()?;
        let timing = if self.eat_kw("BEFORE") {
            Timing::Before
        } else if self.eat_kw("AFTER") {
            Timing::After
        } else if self.eat_kw("INSTEAD") {
            self.expect_kw("OF")?;
            Timing::InsteadOf
        } else {
            Timing::Before
        };
        let event = if self.eat_kw("INSERT") {
            TriggerEvent::Insert
        } else if self.eat_kw("DELETE") {
            TriggerEvent::Delete
        } else {
            self.expect_kw("UPDATE")?;
            let mut cols = Vec::new();
            if self.eat_kw("OF") {
                loop {
                    cols.push(self.name()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
            }
            TriggerEvent::Update(cols)
        };
        self.expect_kw("ON")?;
        // `ON main.t` kept: a trigger of a file may only be on its own database's table.
        let table = self.target_name()?;
        if self.eat_kw("FOR") {
            self.expect_kw("EACH")?;
            if !self.eat_kw("ROW") {
                // FOR EACH STATEMENT: SQLite has none.
                return Err(self.syntax());
            }
        }
        let when = if self.eat_kw("WHEN") {
            let s = self.pos;
            self.expr()?;
            Some(self.pieces(s, self.pos))
        } else {
            None
        };
        self.expect_kw("BEGIN")?;
        let mut body = Vec::new();
        loop {
            if !body.is_empty() && self.eat_kw("END") {
                break;
            }
            let s = self.pos;
            self.trigger_cmd_check()?;
            // trigger_cmd takes a WITH only as a SELECT's: WITH ... INSERT is a syntax error there.
            let st = if self.is_kw("WITH") { Stmt::Select(self.select()?) } else { self.statement()? };
            // An INSERT's RETURNING is in trigger_cmd's grammar (refused by sqlite3AddReturning);
            // an UPDATE's or DELETE's is not.
            if matches!(&st, Stmt::Insert { returning: Some(_), .. }) {
                return Err(Error::Sql("cannot use RETURNING in a trigger".into()));
            }
            if matches!(&st, Stmt::Update { returning: Some(_), .. } | Stmt::Delete { returning: Some(_), .. }) {
                return Err(Error::Sql("near \"RETURNING\": syntax error".into()));
            }
            if !matches!(st, Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. } | Stmt::Select(_)) {
                return Err(Error::Sql(format!("near \"{}\": syntax error", &self.sql[self.toks[s].start..self.toks[s].end])));
            }
            body.push(self.pieces(s, self.pos));
            self.expect_op(";")?;
        }
        Ok(TriggerDef { name, table, timing, event, when, body })
    }

    /// `UPDATE t AS x` / `DELETE FROM t AS x` (or INDEXED BY): SQLite takes them; refused here
    /// rather than read without the alias.
    fn no_dml_alias(&self, what: &str) -> Result<()> {
        let alias = self.is_kw("AS") || (matches!(self.peek().k, K::Word | K::Quoted) && !self.reserved() && !self.is_kw("SET") && !self.is_kw("RETURNING"));
        if alias || self.is_kw("INDEXED") || (self.is_kw("NOT") && self.is_kw_at(1, "INDEXED")) {
            return Err(Error::Unsupported(format!("an alias or INDEXED BY on {what}'s table (SQLite takes it; a later stage here)")));
        }
        Ok(())
    }

    /// What parse.y's trigger_cmd doesn't take, ahead of a statement in a trigger's body: a
    /// table named with its schema (trnm), INSERT ... DEFAULT VALUES.
    fn trigger_cmd_check(&self) -> Result<()> {
        let at = |k: usize| self.peek_at(k);
        let word = |k: usize, w: &str| at(k).k == K::Word && at(k).text.eq_ignore_ascii_case(w);
        let mut k = 0;
        let table_at = if word(0, "INSERT") || word(0, "REPLACE") {
            while at(k).k != K::End && !word(k, "INTO") {
                k += 1;
            }
            k + 1
        } else if word(0, "UPDATE") {
            if word(1, "OR") { 3 } else { 1 }
        } else if word(0, "DELETE") && word(1, "FROM") {
            2
        } else {
            return Ok(());
        };
        if matches!(at(table_at).k, K::Word | K::Quoted | K::Str) && self.is_op_at(table_at + 1, ".") {
            return Err(Error::Sql("qualified table names are not allowed on INSERT, UPDATE, and DELETE statements within triggers".into()));
        }
        if word(0, "INSERT") || word(0, "REPLACE") {
            // INSERT INTO t [(cols)] DEFAULT VALUES
            let mut j = table_at + 1;
            if self.is_op_at(j, "(") {
                while at(j).k != K::End && !self.is_op_at(j, ")") {
                    j += 1;
                }
                j += 1;
            }
            if word(j, "DEFAULT") {
                let t = at(j);
                return Err(Error::Sql(format!("near \"{}\": syntax error", &self.sql[t.start..t.end])));
            }
        }
        Ok(())
    }

    /// The text of tokens s..e, with each NEW.x and OLD.x taken out as a reference.
    fn pieces(&self, s: usize, e: usize) -> Vec<Piece> {
        let mut out = Vec::new();
        let Some(first) = self.toks.get(s) else { return out };
        let mut cur = first.start;
        let mut i = s;
        while i < e {
            let t = &self.toks[i];
            let is_ref = t.k == K::Word && (t.text.eq_ignore_ascii_case("new") || t.text.eq_ignore_ascii_case("old")) && i + 2 < e && self.toks[i + 1].k == K::Op && self.toks[i + 1].text == "." && matches!(self.toks[i + 2].k, K::Word | K::Quoted);
            if is_ref {
                out.push(Piece::Text(self.sql[cur..t.start].to_string()));
                out.push(Piece::Ref { new: t.text.eq_ignore_ascii_case("new"), col: self.toks[i + 2].text.clone() });
                cur = self.toks[i + 2].end;
                i += 3;
                continue;
            }
            i += 1;
        }
        let end = if e > s { self.toks[e - 1].end } else { cur };
        out.push(Piece::Text(self.sql[cur..end.max(cur)].to_string()));
        out
    }

    fn select(&mut self) -> Result<Select> {
        let q0 = self.qualified.len();
        let with = if self.is_kw("WITH") { self.with_clause()? } else { Vec::new() };
        self.select_tail(with, q0)
    }

    /// The rest of a SELECT whose WITH (if any) has been read; `q0`: where the names written
    /// with their schema began before it.
    fn select_tail(&mut self, with: Vec<Cte>, q0: usize) -> Result<Select> {
        let sel = self.select_body(with)?;
        self.no_qualified_cte(&sel.with, q0)?;
        Ok(sel)
    }

    /// main.t is the table t even where a WITH names t (searchWith skips a name with its
    /// schema); the compiler can't tell them apart, so refused.
    fn no_qualified_cte(&self, with: &[Cte], q0: usize) -> Result<()> {
        if let Some(c) = with.iter().find(|c| self.qualified[q0..].iter().any(|q| q.eq_ignore_ascii_case(&c.name))) {
            return Err(Error::Unsupported(format!("the table {} named with its schema where a WITH name {} stands for another", c.name, c.name)));
        }
        Ok(())
    }

    /// WITH [RECURSIVE] name [(columns)] AS (select), ...
    fn with_clause(&mut self) -> Result<Vec<Cte>> {
        let mut with = Vec::new();
        self.expect_kw("WITH")?;
        let recursive = self.eat_kw("RECURSIVE");
        loop {
            let name = self.name()?;
            let mut columns = Vec::new();
            if self.eat_op("(") {
                loop {
                    columns.push(self.name()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op(")")?;
            }
            self.expect_kw("AS")?;
            self.eat_kw("NOT");
            self.eat_kw("MATERIALIZED");
            self.expect_op("(")?;
            let sel = self.select()?;
            self.expect_op(")")?;
            // sqlite3WithAdd: one name once.
            if with.iter().any(|c: &Cte| c.name.eq_ignore_ascii_case(&name)) {
                return Err(Error::Sql(format!("duplicate WITH table name: {name}")));
            }
            with.push(Cte { name, columns, sel, recursive });
            if !self.eat_op(",") {
                break;
            }
        }
        Ok(with)
    }

    fn select_body(&mut self, with: Vec<Cte>) -> Result<Select> {
        let first = self.core()?;
        let first_windows = std::mem::take(&mut self.windows);
        let mut rest = Vec::new();
        // parse.y's oneselect takes an ORDER BY and a LIMIT; one before a UNION, INTERSECT or
        // EXCEPT is an error once the whole SELECT is read (parserDoubleLinkSelect, which reports
        // the one nearest the end).
        let mut misplaced: Option<String> = None;
        loop {
            let (has_order, has_limit) = (self.is_kw("ORDER"), self.is_kw("LIMIT"));
            let at = self.pos;
            // What reading ahead changes, put back if it goes back (a `?` read twice would
            // otherwise be numbered twice).
            let (at_params, at_named, at_qualified) = (self.params, self.named.len(), self.qualified.len());
            let op = if self.eat_kw("UNION") {
                if self.eat_kw("ALL") {
                    Compound::UnionAll
                } else {
                    Compound::Union
                }
            } else if self.eat_kw("INTERSECT") {
                Compound::Intersect
            } else if self.eat_kw("EXCEPT") {
                Compound::Except
            } else if (has_order || has_limit) && !matches!(rest.last().map_or(&first, |r: &(Compound, Core)| &r.1), Core::Values(_)) {
                // Read the clauses; if a compound follows they were misplaced, else they are
                // the SELECT's own: go back and read them below.
                if self.eat_kw("ORDER") {
                    self.expect_kw("BY")?;
                    self.order_terms()?;
                }
                if self.eat_kw("LIMIT") {
                    self.expr()?;
                    if self.eat_op(",") || self.eat_kw("OFFSET") {
                        self.expr()?;
                    }
                }
                if !(self.is_kw("UNION") || self.is_kw("INTERSECT") || self.is_kw("EXCEPT")) {
                    self.pos = at;
                    self.params = at_params;
                    self.named.truncate(at_named);
                    self.qualified.truncate(at_qualified);
                    break;
                }
                let name = if self.is_kw("UNION") && self.peek_at(1).k == K::Word && self.peek_at(1).text.eq_ignore_ascii_case("ALL") {
                    "UNION ALL".to_string()
                } else {
                    self.peek().text.to_ascii_uppercase()
                };
                misplaced = Some(format!("{} clause should come after {name} not before", if has_order { "ORDER BY" } else { "LIMIT" }));
                continue;
            } else {
                break;
            };
            rest.push((op, self.core()?));
            if rest.len() + 1 > MAX_COMPOUND_SELECT {
                return Err(Error::Sql("too many terms in compound SELECT".into()));
            }
        }
        // ORDER BY and LIMIT belong to a SELECT: after VALUES they are a syntax error (parse.y).
        if matches!(rest.last().map_or(&first, |r| &r.1), Core::Values(_)) && (self.is_kw("ORDER") || self.is_kw("LIMIT")) {
            return Err(self.syntax());
        }
        let mut order = Vec::new();
        if self.eat_kw("ORDER") {
            self.expect_kw("BY")?;
            order = self.order_terms()?;
            if rest.is_empty() {
                for t in &mut order {
                    super::window::resolve_named(&mut t.e, &first_windows)?;
                }
            }
        }
        let (mut limit, mut offset) = (None, None);
        if self.eat_kw("LIMIT") {
            let a = self.expr()?;
            if self.eat_op(",") {
                // LIMIT offset, count - in SQLite and MySQL alike.
                offset = Some(a);
                limit = Some(self.expr()?);
            } else {
                limit = Some(a);
                if self.eat_kw("OFFSET") {
                    offset = Some(self.expr()?);
                }
            }
        }
        if let Some(m) = misplaced {
            return Err(Error::Sql(m));
        }
        Ok(Select { with, first, rest, order, limit, offset })
    }

    fn order_terms(&mut self) -> Result<Vec<OrderTerm>> {
        let mut terms = Vec::new();
        loop {
            let e = self.expr()?;
            let desc = if self.eat_kw("DESC") {
                true
            } else {
                self.eat_kw("ASC");
                false
            };
            let mut nulls_first = None;
            if self.eat_kw("NULLS") {
                nulls_first = Some(if self.eat_kw("FIRST") {
                    true
                } else {
                    self.expect_kw("LAST")?;
                    false
                });
            }
            terms.push(OrderTerm { e, desc, nulls_first });
            if !self.eat_op(",") {
                if terms.len() > MAX_COLUMN {
                    return Err(Error::Sql("too many terms in ORDER BY clause".into()));
                }
                return Ok(terms);
            }
        }
    }

    fn core(&mut self) -> Result<Core> {
        if self.eat_kw("VALUES") {
            let mut rows = Vec::new();
            loop {
                self.expect_op("(")?;
                rows.push(self.expr_list()?);
                self.expect_op(")")?;
                if !self.eat_op(",") {
                    break;
                }
            }
            if rows.iter().any(|r| r.len() != rows[0].len()) {
                return Err(Error::Sql("all VALUES must have the same number of terms".into()));
            }
            return Ok(Core::Values(rows));
        }
        self.expect_kw("SELECT")?;
        let distinct = if self.eat_kw("DISTINCT") {
            true
        } else {
            self.eat_kw("ALL");
            false
        };
        let mut cols = Vec::new();
        loop {
            if self.eat_op("*") {
                cols.push(ResultCol::Star);
            } else if matches!(self.peek().k, K::Word | K::Quoted) && self.peek_at(1).k == K::Op && self.peek_at(1).text == "." && self.peek_at(2).text == "*" && self.peek_at(2).k == K::Op {
                let t = self.next().text;
                self.pos += 2;
                cols.push(ResultCol::TableStar(t));
            } else {
                let start = self.peek().start;
                let e = self.expr()?;
                let text = self.sql[start..self.toks[self.pos - 1].end].to_string();
                let alias = if self.eat_kw("AS") {
                    Some(self.name()?)
                } else if matches!(self.peek().k, K::Quoted | K::Str) || (self.peek().k == K::Word && !self.reserved()) {
                    Some(self.name()?)
                } else {
                    None
                };
                cols.push(ResultCol::Expr(e, alias, text));
            }
            if !self.eat_op(",") {
                break;
            }
        }
        let from = if self.eat_kw("FROM") { Some(self.from()?) } else { None };
        let filter = if self.eat_kw("WHERE") { Some(self.expr()?) } else { None };
        let mut group = Vec::new();
        let mut having = None;
        if self.eat_kw("GROUP") {
            self.expect_kw("BY")?;
            group = self.expr_list()?;
            if group.len() > MAX_COLUMN {
                return Err(Error::Sql("too many terms in GROUP BY clause".into()));
            }
        }
        if self.eat_kw("HAVING") {
            having = Some(self.expr()?);
        }
        let mut defs: Vec<(String, WindowSpec)> = Vec::new();
        if self.eat_kw("WINDOW") {
            loop {
                let name = self.name()?;
                self.expect_kw("AS")?;
                self.expect_op("(")?;
                let spec = self.window_spec()?;
                defs.push((name, spec));
                if !self.eat_op(",") {
                    break;
                }
            }
        }
        for c in &mut cols {
            if let ResultCol::Expr(e, ..) = c {
                super::window::resolve_named(e, &defs)?;
            }
        }
        if let Some(h) = &mut having {
            super::window::resolve_named(h, &defs)?;
        }
        self.windows = defs;
        Ok(Core::Select { distinct, cols, from, filter, group, having })
    }

    /// A window's definition, after its "(": [base] [PARTITION BY ...] [ORDER BY ...] [frame] ")".
    fn window_spec(&mut self) -> Result<WindowSpec> {
        let mut base = None;
        if matches!(self.peek().k, K::Word | K::Quoted) && !["PARTITION", "ORDER", "RANGE", "ROWS", "GROUPS"].iter().any(|k| self.is_kw(k)) {
            base = Some(self.name()?);
        }
        let mut partition = Vec::new();
        if self.eat_kw("PARTITION") {
            self.expect_kw("BY")?;
            partition = self.expr_list()?;
        }
        let mut order = Vec::new();
        if self.eat_kw("ORDER") {
            self.expect_kw("BY")?;
            order = self.order_terms()?;
        }
        let unit = if self.eat_kw("ROWS") {
            Some(FrameUnit::Rows)
        } else if self.eat_kw("RANGE") {
            Some(FrameUnit::Range)
        } else if self.eat_kw("GROUPS") {
            Some(FrameUnit::Groups)
        } else {
            None
        };
        let frame = match unit {
            None => None,
            Some(unit) => {
                let (start, end) = if self.eat_kw("BETWEEN") {
                    let a = self.frame_bound()?;
                    self.expect_kw("AND")?;
                    (a, self.frame_bound()?)
                } else {
                    (self.frame_bound()?, FrameBound::CurrentRow)
                };
                let bad = matches!(start, FrameBound::UnboundedFollowing)
                    || matches!(end, FrameBound::UnboundedPreceding)
                    || (matches!(start, FrameBound::CurrentRow) && matches!(end, FrameBound::Preceding(_)))
                    || (matches!(start, FrameBound::Following(_)) && matches!(end, FrameBound::Preceding(_) | FrameBound::CurrentRow));
                if bad {
                    return Err(Error::Sql("unsupported frame specification".into()));
                }
                let mut exclude = Exclude::NoOthers;
                if self.eat_kw("EXCLUDE") {
                    exclude = if self.eat_kw("NO") {
                        self.expect_kw("OTHERS")?;
                        Exclude::NoOthers
                    } else if self.eat_kw("CURRENT") {
                        self.expect_kw("ROW")?;
                        Exclude::CurrentRow
                    } else if self.eat_kw("GROUP") {
                        Exclude::Group
                    } else {
                        self.expect_kw("TIES")?;
                        Exclude::Ties
                    };
                }
                if unit == FrameUnit::Range && order.len() != 1 && (matches!(start, FrameBound::Preceding(_) | FrameBound::Following(_)) || matches!(end, FrameBound::Preceding(_) | FrameBound::Following(_))) {
                    return Err(Error::Sql("RANGE with offset PRECEDING/FOLLOWING requires one ORDER BY expression".into()));
                }
                Some(Frame { unit, start, end, exclude })
            }
        };
        self.expect_op(")")?;
        Ok(WindowSpec { base, partition, order, frame })
    }

    fn frame_bound(&mut self) -> Result<FrameBound> {
        if self.eat_kw("UNBOUNDED") {
            if self.eat_kw("PRECEDING") {
                return Ok(FrameBound::UnboundedPreceding);
            }
            self.expect_kw("FOLLOWING")?;
            return Ok(FrameBound::UnboundedFollowing);
        }
        if self.eat_kw("CURRENT") {
            self.expect_kw("ROW")?;
            return Ok(FrameBound::CurrentRow);
        }
        let e = self.expr()?;
        if self.eat_kw("PRECEDING") {
            return Ok(FrameBound::Preceding(e));
        }
        self.expect_kw("FOLLOWING")?;
        Ok(FrameBound::Following(e))
    }

    fn source(&mut self) -> Result<Source> {
        if self.eat_op("(") {
            if self.is_kw("SELECT") || self.is_kw("VALUES") || self.is_kw("WITH") {
                let sel = self.select()?;
                self.expect_op(")")?;
                let alias = self.alias()?;
                return Ok(Source::Sub { sel: Box::new(sel), alias });
            }
            return Err(Error::Unsupported("a parenthesised join in FROM".into()));
        }
        let mut name = self.name()?;
        let mut schema = None;
        if self.eat_op(".") {
            // schema.table: main, temp or an attached database's name, found when the statement
            // runs ("no such table: x.t" if there is none of that name).
            schema = Some(std::mem::replace(&mut name, self.name()?));
            self.qualified.push(name.clone());
        }
        if self.eat_op("(") {
            let args = if self.is_op(")") { Vec::new() } else { self.expr_list()? };
            self.expect_op(")")?;
            let alias = self.alias()?;
            return Ok(Source::Func { name: name.to_ascii_lowercase(), args, alias });
        }
        let alias = self.alias()?;
        let mut indexed = None;
        if self.eat_kw("INDEXED") {
            self.expect_kw("BY")?;
            indexed = Some(self.name()?);
        } else if self.is_kw("NOT") && self.is_kw_at(1, "INDEXED") {
            // NOT INDEXED: kept as an empty name (no index at all).
            self.pos += 2;
            indexed = Some(String::new());
        }
        Ok(Source::Table { name, alias, indexed, schema })
    }

    fn alias(&mut self) -> Result<Option<String>> {
        if self.eat_kw("AS") {
            return Ok(Some(self.name()?));
        }
        if matches!(self.peek().k, K::Quoted | K::Str) || (self.peek().k == K::Word && !self.reserved()) {
            return Ok(Some(self.name()?));
        }
        Ok(None)
    }

    /// `( a JOIN b ... )` in FROM: a join in parentheses. Only inner joins are taken, and
    /// spliced into the FROM around them, which is the same join.
    fn join_group(&mut self) -> Result<Option<From>> {
        if !self.is_op("(") || self.is_kw_at(1, "SELECT") || self.is_kw_at(1, "VALUES") || self.is_kw_at(1, "WITH") {
            return Ok(None);
        }
        // `((SELECT ...))`: a subquery in extra parentheses, left to source().
        if self.is_op_at(1, "(") && (self.is_kw_at(2, "SELECT") || self.is_kw_at(2, "VALUES") || self.is_kw_at(2, "WITH")) {
            return Ok(None);
        }
        self.pos += 1;
        let f = self.from()?;
        self.expect_op(")")?;
        if self.is_kw("AS") || (matches!(self.peek().k, K::Word | K::Quoted) && !self.reserved()) {
            return Err(Error::Unsupported("an alias on a join in parentheses".into()));
        }
        Ok(Some(f))
    }

    fn from(&mut self) -> Result<From> {
        let mut joins = Vec::new();
        let first = match self.join_group()? {
            Some(g) => {
                joins.extend(g.joins);
                g.first
            }
            None => self.source()?,
        };
        loop {
            let (kind, natural) = if self.eat_op(",") {
                (JoinKind::Inner, false)
            } else {
                let natural = self.eat_kw("NATURAL");
                let kind = if self.eat_kw("LEFT") {
                    self.eat_kw("OUTER");
                    JoinKind::Left
                } else if self.eat_kw("RIGHT") {
                    self.eat_kw("OUTER");
                    JoinKind::Right
                } else if self.eat_kw("FULL") {
                    self.eat_kw("OUTER");
                    JoinKind::Full
                } else {
                    if !self.eat_kw("INNER") {
                        self.eat_kw("CROSS");
                    }
                    JoinKind::Inner
                };
                if !self.eat_kw("JOIN") {
                    if natural || kind != JoinKind::Inner {
                        return Err(self.syntax());
                    }
                    break;
                }
                (kind, natural)
            };
            let group = self.join_group()?;
            // A later join in parentheses is spliced in only when all of it is inner (the first
            // one may be anything: joins go left to right, so it is the same join unbracketed).
            if group.as_ref().is_some_and(|g| kind != JoinKind::Inner || natural || g.joins.iter().any(|j| j.kind != JoinKind::Inner || j.natural)) {
                return Err(Error::Unsupported("an outer or NATURAL join with a join in parentheses".into()));
            }
            let (src, inside) = match group {
                Some(g) => (g.first, g.joins),
                None => (self.source()?, Vec::new()),
            };
            let mut on = None;
            let mut using = Vec::new();
            if self.eat_kw("ON") {
                on = Some(self.expr()?);
            } else if self.eat_kw("USING") {
                self.expect_op("(")?;
                loop {
                    using.push(self.name()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op(")")?;
            }
            if natural && (on.is_some() || !using.is_empty()) {
                return Err(Error::Sql("a NATURAL join may not have an ON or USING clause".into()));
            }
            if inside.is_empty() {
                joins.push(Join { kind, natural, src, on, using });
                continue;
            }
            // A join in parentheses: its tables spliced in, the ON after it put on its last join
            // (all inner, so where an ON goes makes no difference).
            if !using.is_empty() {
                return Err(Error::Unsupported("USING after a join in parentheses".into()));
            }
            joins.push(Join { kind, natural, src, on: None, using: Vec::new() });
            joins.extend(inside);
            if let (Some(c), Some(last)) = (on, joins.last_mut()) {
                last.on = Some(match last.on.take() {
                    Some(o) => Expr::Bin(BinOp::And, Box::new(o), Box::new(c)),
                    None => c,
                });
            }
        }
        Ok(From { first, joins })
    }

    fn expr_list(&mut self) -> Result<Vec<Expr>> {
        let mut v = vec![self.expr()?];
        while self.eat_op(",") {
            v.push(self.expr()?);
        }
        Ok(v)
    }

    /// An expression, its tree no taller than SQLite allows (1000: "Expression tree is too large")
    /// nor than this thread's stack can carry through the walks over it.
    pub fn expr(&mut self) -> Result<Expr> {
        if self.nest > 0 {
            return self.expr_any_height();
        }
        let limit = crate::stack::expr_depth_limit();
        self.nest += 1;
        let e = self.expr_any_height();
        self.nest -= 1;
        let e = e?;
        let h = height(&e, 1001);
        if h > 1000 {
            return Err(Error::Sql("Expression tree is too large (maximum depth 1000)".into()));
        }
        if h > limit {
            return Err(Error::Unsupported(format!("an expression {h} levels deep: this thread's stack carries {limit} (SQLite takes up to 1000: run it on a thread with a larger stack)")));
        }
        Ok(e)
    }

    fn expr_any_height(&mut self) -> Result<Expr> {
        crate::stack::check()?;
        // SQLite 3.54.1's parser has a stack of 2500 entries (SQLITE_MAX_PARSER_DEPTH) and says
        // "Recursion limit" past it. A level of parentheses costs it 1 entry (2493 levels pass), a
        // function's argument or a CASE about 5 (499 pass): where each level falls can't be told
        // here as its grammar would, so every level counts as the dearest, 5. Then a statement
        // SQLite refuses is never answered here: from 480 levels it is refused, clearly.
        if self.depth + 5 > 2400 {
            return Err(Error::Unsupported("an expression nested 480 levels deep or more (SQLite 3.54.1 stops between 499 and 2493 levels, by construct, with \"Recursion limit\")".into()));
        }
        self.depth += 5;
        let r = self.expr_body();
        self.depth -= 5;
        r
    }

    fn expr_body(&mut self) -> Result<Expr> {
        self.or()
    }

    fn or(&mut self) -> Result<Expr> {
        let mut l = self.and()?;
        while self.eat_kw("OR") {
            l = Expr::Bin(BinOp::Or, Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<Expr> {
        let mut l = self.not()?;
        while self.eat_kw("AND") {
            l = Expr::Bin(BinOp::And, Box::new(l), Box::new(self.not()?));
        }
        Ok(l)
    }

    fn not(&mut self) -> Result<Expr> {
        if self.eat_kw("NOT") {
            return Ok(Expr::Unary(UnOp::Not, Box::new(self.not()?)));
        }
        self.equality()
    }

    fn equality(&mut self) -> Result<Expr> {
        let mut l = self.comparison()?;
        loop {
            let op = match self.peek() {
                t if t.k == K::Op && (t.text == "=" || t.text == "==") => Some(BinOp::Eq),
                t if t.k == K::Op && (t.text == "!=" || t.text == "<>") => Some(BinOp::Ne),
                _ => None,
            };
            if let Some(op) = op {
                self.pos += 1;
                let r = self.comparison()?;
                l = compare_rows(op, l, r)?;
                continue;
            }
            if self.eat_op("<=>") {
                let r = self.comparison()?;
                l = is_rows(l, r, false)?;
                continue;
            }
            if self.eat_kw("IS") {
                l = self.is_tail(l)?;
                continue;
            }
            if self.eat_kw("ISNULL") {
                l = Expr::Is { l: Box::new(l), r: Box::new(Expr::Lit(Value::Null)), not: false };
                continue;
            }
            if self.eat_kw("NOTNULL") || (self.is_kw("NOT") && self.is_kw_at(1, "NULL") && {
                self.pos += 1;
                true
            } && self.eat_kw("NULL"))
            {
                l = Expr::Is { l: Box::new(l), r: Box::new(Expr::Lit(Value::Null)), not: true };
                continue;
            }
            let not = self.is_kw("NOT") && (self.is_kw_at(1, "IN") || self.is_kw_at(1, "LIKE") || self.is_kw_at(1, "GLOB") || self.is_kw_at(1, "BETWEEN"));
            if not {
                self.pos += 1;
            }
            if self.eat_kw("IN") {
                l = self.in_tail(l, not)?;
                continue;
            }
            let glob = self.is_kw("GLOB");
            if self.eat_kw("LIKE") || self.eat_kw("GLOB") {
                l = self.like_tail(l, not, glob)?;
                continue;
            }
            if self.eat_kw("BETWEEN") {
                l = self.between_tail(l, not)?;
                continue;
            }
            if not {
                self.pos -= 1;
            }
            return Ok(l);
        }
    }

    /// After `l IS`: [NOT] [DISTINCT FROM] and the right side.
    fn is_tail(&mut self, l: Expr) -> Result<Expr> {
        let mut not = self.eat_kw("NOT");
        if self.eat_kw("DISTINCT") {
            self.expect_kw("FROM")?;
            not = !not;
        }
        let at = self.pos;
        let r = self.comparison()?;
        // `x IS [NOT] TRUE / FALSE`, the keyword alone on the right: x's truth, as SQLite's
        // resolver makes it (TK_TRUTH): 2 IS TRUE is 1, NULL IS TRUE is 0, never NULL.
        if self.pos == at + 1 && (self.toks[at].text.eq_ignore_ascii_case("TRUE") || self.toks[at].text.eq_ignore_ascii_case("FALSE")) && self.toks[at].k == K::Word {
            let want_true = self.toks[at].text.eq_ignore_ascii_case("TRUE");
            let lit = |n: i64| Expr::Lit(Value::Integer(n));
            let x = Box::new(l);
            // CASE WHEN x IS NULL THEN <null case> WHEN x THEN <true case> ELSE <false case> END
            let (if_null, if_true, if_false) = match (want_true, not) {
                (true, false) => (0, 1, 0),
                (true, true) => (1, 0, 1),
                (false, false) => (0, 0, 1),
                (false, true) => (1, 1, 0),
            };
            return Ok(Expr::Case {
                base: None,
                whens: vec![(Expr::Is { l: x.clone(), r: Box::new(Expr::Lit(Value::Null)), not: false }, lit(if_null)), (*x, lit(if_true))],
                otherwise: Some(Box::new(lit(if_false))),
            });
        }
        is_rows(l, r, not)
    }

    /// After `l [NOT] IN`: a subquery, a list, or a table's name.
    fn in_tail(&mut self, l: Expr, not: bool) -> Result<Expr> {
        Ok(if self.eat_op("(") {
            if self.is_kw("SELECT") || self.is_kw("VALUES") || self.is_kw("WITH") {
                let sel = self.select()?;
                self.expect_op(")")?;
                match l {
                    // (a, b) IN (SELECT x, y ...): compared row by row when it runs.
                    l @ Expr::Row(_) => Expr::InSelect { e: Box::new(l), sel: Box::new(sel), not },
                    l => Expr::InSelect { e: Box::new(l), sel: Box::new(sel), not },
                }
            } else {
                let list = if self.is_op(")") { Vec::new() } else { self.expr_list()? };
                self.expect_op(")")?;
                match l {
                    Expr::Row(parts) => {
                        // (a, b) IN ((1, 2), (3, 4)): any of the rows equal.
                        let mut any: Option<Expr> = None;
                        for item in list {
                            let eq = compare_rows(BinOp::Eq, Expr::Row(parts.clone()), item)?;
                            any = Some(match any {
                                None => eq,
                                Some(a) => Expr::Bin(BinOp::Or, Box::new(a), Box::new(eq)),
                            });
                        }
                        let any = any.unwrap_or(Expr::Lit(Value::Integer(0)));
                        if not { Expr::Unary(UnOp::Not, Box::new(any)) } else { any }
                    }
                    l => Expr::InList { e: Box::new(l), list, not },
                }
            }
        } else {
            // IN table-name
            let name = self.name()?;
            let sel = Select {
                with: Vec::new(),
                first: Core::Select {
                    distinct: false,
                    cols: vec![ResultCol::Star],
                    from: Some(From { first: Source::Table { name, alias: None, indexed: None, schema: None }, joins: Vec::new() }),
                    filter: None,
                    group: Vec::new(),
                    having: None,
                },
                rest: Vec::new(),
                order: Vec::new(),
                limit: None,
                offset: None,
            };
            Expr::InSelect { e: Box::new(l), sel: Box::new(sel), not }
        })
    }

    /// After `l [NOT] LIKE` (or GLOB): the pattern and its ESCAPE.
    fn like_tail(&mut self, l: Expr, not: bool, glob: bool) -> Result<Expr> {
        let pat = self.comparison()?;
        let esc = if self.eat_kw("ESCAPE") { Some(Box::new(self.comparison()?)) } else { None };
        Ok(Expr::Like { e: Box::new(l), pat: Box::new(pat), esc, not, glob })
    }

    /// After `l [NOT] BETWEEN`: `lo AND hi`.
    fn between_tail(&mut self, l: Expr, not: bool) -> Result<Expr> {
        let lo = self.comparison()?;
        self.expect_kw("AND")?;
        let hi = self.comparison()?;
        if [&l, &lo, &hi].iter().any(|x| matches!(x, Expr::Row(_))) {
            // Row values: x >= lo AND x <= hi, each compared as rows (exprCodeBetween).
            let both = and(compare_rows(BinOp::Ge, l.clone(), lo)?, compare_rows(BinOp::Le, l, hi)?);
            return Ok(if not { Expr::Unary(UnOp::Not, Box::new(both)) } else { both });
        }
        Ok(Expr::Between { e: Box::new(l), lo: Box::new(lo), hi: Box::new(hi), not })
    }

    fn comparison(&mut self) -> Result<Expr> {
        let mut l = self.bits()?;
        loop {
            let op = match self.peek() {
                t if t.k == K::Op && t.text == "<" => BinOp::Lt,
                t if t.k == K::Op && t.text == "<=" => BinOp::Le,
                t if t.k == K::Op && t.text == ">" => BinOp::Gt,
                t if t.k == K::Op && t.text == ">=" => BinOp::Ge,
                _ => return Ok(l),
            };
            self.pos += 1;
            let r = self.bits()?;
            l = compare_rows(op, l, r)?;
        }
    }

    fn bits(&mut self) -> Result<Expr> {
        let mut l = self.add()?;
        loop {
            let op = match self.peek() {
                t if t.k == K::Op && t.text == "<<" => BinOp::Shl,
                t if t.k == K::Op && t.text == ">>" => BinOp::Shr,
                t if t.k == K::Op && t.text == "&" => BinOp::BitAnd,
                t if t.k == K::Op && t.text == "|" => BinOp::BitOr,
                _ => return Ok(l),
            };
            self.pos += 1;
            l = Expr::Bin(op, Box::new(l), Box::new(self.add()?));
        }
    }

    fn add(&mut self) -> Result<Expr> {
        let mut l = self.mul()?;
        loop {
            let op = match self.peek() {
                t if t.k == K::Op && t.text == "+" => BinOp::Add,
                t if t.k == K::Op && t.text == "-" => BinOp::Sub,
                _ => return Ok(l),
            };
            self.pos += 1;
            l = Expr::Bin(op, Box::new(l), Box::new(self.mul()?));
        }
    }

    fn mul(&mut self) -> Result<Expr> {
        let mut l = self.concat()?;
        loop {
            let op = match self.peek() {
                t if t.k == K::Op && t.text == "*" => BinOp::Mul,
                t if t.k == K::Op && t.text == "/" => BinOp::Div,
                t if t.k == K::Op && t.text == "%" => BinOp::Rem,
                _ => return Ok(l),
            };
            self.pos += 1;
            l = Expr::Bin(op, Box::new(l), Box::new(self.concat()?));
        }
    }

    fn concat(&mut self) -> Result<Expr> {
        let mut l = self.unary()?;
        loop {
            if self.eat_op("||") {
                l = Expr::Bin(BinOp::Concat, Box::new(l), Box::new(self.unary()?));
            } else if self.is_op("->") || self.is_op("->>") {
                let op = self.next().text;
                let r = self.unary()?;
                l = Expr::Func { name: op, args: vec![l, r], star: false, distinct: false, order: Vec::new(), filter: None };
            } else {
                return Ok(l);
            }
        }
    }

    fn unary(&mut self) -> Result<Expr> {
        crate::stack::check()?;
        let op = match self.peek() {
            t if t.k == K::Op && t.text == "-" => Some(UnOp::Neg),
            t if t.k == K::Op && t.text == "+" => Some(UnOp::Pos),
            t if t.k == K::Op && t.text == "~" => Some(UnOp::BitNot),
            _ => None,
        };
        if let Some(op) = op {
            self.pos += 1;
            let e = self.unary()?;
            // -0x8000000000000000: SQLite's codeInteger refuses a negated hex literal that is the
            // smallest integer ("hex literal too big").
            if op == UnOp::Neg {
                if let Expr::Lit(Value::Integer(i64::MIN)) = e {
                    let t = &self.toks[self.pos - 1].text;
                    if t.starts_with("0x") || t.starts_with("0X") {
                        return Err(Error::Sql(format!("hex literal too big: -{t}")));
                    }
                }
            }
            // -9223372036854775808 is an integer, though 9223372036854775808 alone is not.
            if op == UnOp::Neg {
                if let Expr::Lit(Value::Real(r)) = e {
                    if r == 9_223_372_036_854_775_808.0 && self.toks[self.pos - 1].text == "9223372036854775808" {
                        return Ok(Expr::Lit(Value::Integer(i64::MIN)));
                    }
                }
            }
            return Ok(Expr::Unary(op, Box::new(e)));
        }
        let mut e = self.primary()?;
        while self.eat_kw("COLLATE") {
            let name = self.name()?;
            e = Expr::Collate(Box::new(e), name);
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr> {
        crate::stack::check()?;
        let t = self.peek().clone();
        match &t.k {
            K::Num => {
                self.pos += 1;
                Ok(Expr::Lit(number(&t.text)?))
            }
            K::Str => {
                self.pos += 1;
                Ok(Expr::Lit(Value::Text(t.text)))
            }
            K::Blob(b) => {
                self.pos += 1;
                Ok(Expr::Lit(Value::Blob(b.clone())))
            }
            K::Param => self.param(&t),
            K::Op if t.text == "(" => self.paren_primary(),
            K::Word => {
                let w = t.text.to_ascii_uppercase();
                match w.as_str() {
                    "NULL" => {
                        self.pos += 1;
                        return Ok(Expr::Lit(Value::Null));
                    }
                    "TRUE" => {
                        self.pos += 1;
                        return Ok(Expr::Lit(Value::Integer(1)));
                    }
                    "FALSE" => {
                        self.pos += 1;
                        return Ok(Expr::Lit(Value::Integer(0)));
                    }
                    "CURRENT_TIME" | "CURRENT_DATE" | "CURRENT_TIMESTAMP" => {
                        self.pos += 1;
                        let f = match w.as_str() {
                            "CURRENT_TIME" => "time",
                            "CURRENT_DATE" => "date",
                            _ => "datetime",
                        };
                        return Ok(Expr::Func { name: f.into(), args: vec![Expr::Lit(Value::Text("now".into()))], star: false, distinct: false, order: Vec::new(), filter: None });
                    }
                    "CASE" => return self.case_expr(),
                    "CAST" => return self.cast_expr(),
                    "EXISTS" if self.peek_at(1).text == "(" => {
                        self.pos += 2;
                        let sel = self.select()?;
                        self.expect_op(")")?;
                        return Ok(Expr::Exists(Box::new(sel)));
                    }
                    "RAISE" if self.peek_at(1).text == "(" => return self.raise_expr(),
                    _ => {}
                }
                if self.peek_at(1).k == K::Op && self.peek_at(1).text == "(" {
                    return self.func_call(&t);
                }
                if self.reserved() {
                    return Err(self.syntax());
                }
                self.column()
            }
            K::Quoted => self.column(),
            _ => Err(self.syntax()),
        }
    }

    /// A parameter: `?`, `?NNN` or a named one.
    fn param(&mut self, t: &Token) -> Result<Expr> {
        self.pos += 1;
        let n = if t.text == "?" {
            self.params += 1;
            self.params - 1
        } else if let Some(num) = t.text.strip_prefix('?') {
            // sqlite3ExprAssignVarNumber: ?0, and a number past the limit, refused alike.
            let n: usize = match num.parse() {
                Ok(n) if (1..=MAX_VARIABLE_NUMBER).contains(&n) => n,
                _ => return Err(Error::Sql(format!("variable number must be between ?1 and ?{MAX_VARIABLE_NUMBER}"))),
            };
            self.params = self.params.max(n);
            n - 1
        } else if let Some(&(_, n)) = self.named.iter().find(|(name, _)| *name == t.text) {
            n
        } else {
            self.params += 1;
            self.named.push((t.text.clone(), self.params - 1));
            self.params - 1
        };
        if self.params > MAX_VARIABLE_NUMBER {
            return Err(Error::Sql("too many SQL variables".into()));
        }
        Ok(Expr::Param(n))
    }

    /// After `(`: a subquery, a row value, or an expression in parentheses.
    fn paren_primary(&mut self) -> Result<Expr> {
        self.pos += 1;
        if self.is_kw("SELECT") || self.is_kw("VALUES") || self.is_kw("WITH") {
            let sel = self.select()?;
            self.expect_op(")")?;
            return Ok(Expr::Subquery(Box::new(sel)));
        }
        let e = self.expr()?;
        if self.eat_op(",") {
            let mut parts = vec![e];
            parts.extend(self.expr_list()?);
            self.expect_op(")")?;
            return Ok(Expr::Row(parts));
        }
        self.expect_op(")")?;
        Ok(e)
    }

    /// CASE ... END, from its first keyword.
    fn case_expr(&mut self) -> Result<Expr> {
        self.pos += 1;
        let base = if self.is_kw("WHEN") { None } else { Some(Box::new(self.expr()?)) };
        let mut whens = Vec::new();
        while self.eat_kw("WHEN") {
            let w = self.expr()?;
            self.expect_kw("THEN")?;
            whens.push((w, self.expr()?));
        }
        if whens.is_empty() {
            return Err(self.syntax());
        }
        let otherwise = if self.eat_kw("ELSE") { Some(Box::new(self.expr()?)) } else { None };
        self.expect_kw("END")?;
        // CASE (a, b) WHEN (1, 2): each WHEN a comparison of rows.
        if let Some(b) = base.as_deref().filter(|b| matches!(b, Expr::Row(_)) || whens.iter().any(|(w, _)| matches!(w, Expr::Row(_)))) {
            let b = b.clone();
            let whens = whens.into_iter().map(|(w, t)| Ok((compare_rows(BinOp::Eq, b.clone(), w)?, t))).collect::<Result<Vec<_>>>()?;
            return Ok(Expr::Case { base: None, whens, otherwise });
        }
        Ok(Expr::Case { base, whens, otherwise })
    }

    /// CAST(e AS type), from its keyword.
    fn cast_expr(&mut self) -> Result<Expr> {
        self.pos += 1;
        self.expect_op("(")?;
        let e = self.expr()?;
        self.expect_kw("AS")?;
        let start = self.peek().start;
        let mut end = start;
        while !self.is_op(")") && self.peek().k != K::End {
            if self.eat_op("(") {
                while !self.eat_op(")") {
                    if self.next().k == K::End {
                        return Err(self.syntax());
                    }
                }
            } else {
                self.pos += 1;
            }
            end = self.toks[self.pos - 1].end;
        }
        let type_name = self.sql[start..end].to_string();
        self.expect_op(")")?;
        Ok(Expr::Cast(Box::new(e), type_name))
    }

    /// RAISE(kind[, message]), from its keyword.
    fn raise_expr(&mut self) -> Result<Expr> {
        self.pos += 2;
        let kind = if self.eat_kw("IGNORE") {
            RaiseKind::Ignore
        } else if self.eat_kw("ROLLBACK") {
            RaiseKind::Rollback
        } else if self.eat_kw("ABORT") {
            RaiseKind::Abort
        } else {
            self.expect_kw("FAIL")?;
            RaiseKind::Fail
        };
        // RAISE(kind, expr): the message any expression (parse.y since 3.47).
        let mut msg = None;
        if kind != RaiseKind::Ignore {
            self.expect_op(",")?;
            msg = Some(Box::new(self.expr()?));
        }
        self.expect_op(")")?;
        Ok(Expr::Raise(kind, msg))
    }

    /// A function's call, from its name: its arguments, ORDER BY, FILTER and OVER.
    fn func_call(&mut self, t: &Token) -> Result<Expr> {
        self.pos += 2;
        let mut args = Vec::new();
        let mut star = false;
        let distinct = self.eat_kw("DISTINCT");
        // f(ALL x): the same as f(x).
        if !distinct && !self.is_op_at(1, ")") && !self.is_op_at(1, ",") {
            self.eat_kw("ALL");
        }
        if self.eat_op("*") {
            star = true;
        } else if !self.is_op(")") && !self.is_kw("ORDER") {
            args = self.expr_list()?;
            // sqlite3ExprFunction, as the call is parsed: the name as it is written.
            if args.len() > MAX_FUNCTION_ARG {
                return Err(Error::Sql(format!("too many arguments on function {}", t.text)));
            }
        }
        // f(args ORDER BY ...): parse.y's aggregate ORDER BY (not after *).
        let mut order = Vec::new();
        if !star && self.eat_kw("ORDER") {
            self.expect_kw("BY")?;
            order = self.order_terms()?;
        }
        self.expect_op(")")?;
        let name = t.text.to_ascii_lowercase();
        if !order.is_empty() {
            if args.is_empty() {
                // sqlite3ExprAddFunctionOrderBy: ignored on a call with no arguments.
                order.clear();
            } else if !super::func::is_aggregate(&name, args.len(), false) || self.is_kw_at(0, "OVER") || (self.is_kw("FILTER") && self.filter_then_over()) {
                // resolve.c, as it says it of a call that isn't an aggregate's (a
                // window function's included).
                let known = super::func::exists(&name) || super::func::is_aggregate(&name, args.len(), false) || super::window::window_only(&name);
                return Err(Error::Sql(if known { format!("ORDER BY may not be used with non-aggregate {}()", t.text) } else { format!("no such function: {}", t.text) }));
            }
        }
        let mut filter = None;
        if self.eat_kw("FILTER") {
            self.expect_op("(")?;
            self.expect_kw("WHERE")?;
            filter = Some(Box::new(self.expr()?));
            self.expect_op(")")?;
        }
        let func = Expr::Func { name: name.clone(), args, star, distinct, order, filter: None };
        if self.eat_kw("OVER") {
            // sqlite3WindowAttach: FILTER on a window function that is not an aggregate.
            if filter.is_some() && super::window::window_only(&name) {
                return Err(Error::Sql("FILTER clause may only be used with aggregate window functions".into()));
            }
            let over = if self.eat_op("(") { WindowOver::Spec(Box::new(self.window_spec()?)) } else { WindowOver::Named(self.name()?) };
            return Ok(Expr::Window { func: Box::new(func), filter, over });
        }
        if super::window::window_only(&name) {
            return Err(Error::Sql(format!("misuse of window function {name}()")));
        }
        if let Some(f) = filter {
            // An aggregate's FILTER: only the rows it lets through are given to it.
            let Expr::Func { name, args, star, distinct, order, .. } = func else { unreachable!() };
            // As SQLite's resolver says it of a function that isn't an aggregate.
            if !super::func::is_aggregate(&name, 1, true) && !super::func::is_aggregate(&name, 2, false) {
                return Err(Error::Sql(if super::func::exists(&name) { format!("FILTER may not be used with non-aggregate {}()", t.text) } else { format!("no such function: {}", t.text) }));
            }
            return Ok(Expr::Func { name, args, star, distinct, order, filter: Some(f) });
        }
        Ok(func)
    }

    /// At FILTER (WHERE ...): whether OVER follows its closing parenthesis.
    fn filter_then_over(&self) -> bool {
        let mut depth = 0usize;
        let mut i = 1;
        loop {
            let t = self.peek_at(i);
            if t.k == K::End {
                return false;
            }
            if t.k == K::Op && t.text == "(" {
                depth += 1;
            } else if t.k == K::Op && t.text == ")" {
                depth -= 1;
                if depth == 0 {
                    return self.is_kw_at(i + 1, "OVER");
                }
            }
            i += 1;
        }
    }

    fn column(&mut self) -> Result<Expr> {
        let t = self.next();
        let dq = t.k == K::Quoted && self.sql.as_bytes().get(t.start) == Some(&b'"');
        let first = t.text;
        if self.eat_op(".") {
            let second = self.name()?;
            if self.eat_op(".") {
                // schema.table.column: a schema other than main or temp names no column (the
                // whole name in the message, as SQLite gives it).
                let third = self.name()?;
                return Ok(Expr::Col { table: Some(schema_qualified(&first, &second)), name: third, dq: false });
            }
            return Ok(Expr::Col { table: Some(first), name: second, dq: false });
        }
        Ok(Expr::Col { table: None, name: first, dq })
    }
}

/// A CREATE TABLE's definition, read by parse.y's grammar (create_table_args): its columns
/// with their constraints, then the table constraints and options. A word the grammar doesn't
/// take there is SQLite's syntax error.
pub(crate) fn table_def(sql: &str) -> Result<TableDef> {
    let mut p = Parser { sql, toks: tokenize(sql)?, pos: 0, params: 0, named: Vec::new(), windows: Vec::new(), nest: 0, depth: 0, qualified: Vec::new() };
    p.expect_kw("CREATE")?;
    if !p.eat_kw("TEMP") {
        p.eat_kw("TEMPORARY");
    }
    p.expect_kw("TABLE")?;
    if p.eat_kw("IF") {
        p.expect_kw("NOT")?;
        p.expect_kw("EXISTS")?;
    }
    let mut name = p.name()?;
    if p.eat_op(".") {
        name = p.name()?;
    }
    p.expect_op("(")?;
    let mut def = TableDef { name, columns: Vec::new(), constraints: Vec::new(), without_rowid: false, strict: false };
    // The columns, until a table constraint or the closing parenthesis.
    loop {
        if !def.columns.is_empty() && TABLE_CONS.iter().any(|k| p.is_kw(k)) {
            break;
        }
        let col = p.column_def()?;
        if def.columns.len() + 1 > MAX_COLUMN {
            return Err(Error::Sql(format!("too many columns on {}", def.name)));
        }
        def.columns.push(col);
        if !p.eat_op(",") {
            break;
        }
    }
    // conslist: table constraints, the commas between them optional.
    if !p.is_op(")") {
        loop {
            p.table_cons(&mut def.constraints)?;
            if p.is_op(")") {
                break;
            }
            p.eat_op(",");
        }
    }
    p.expect_op(")")?;
    // table_option_set
    loop {
        let t = p.peek().clone();
        if t.k == K::End || p.is_op(";") {
            break;
        }
        if p.eat_kw("WITHOUT") {
            let w = p.next();
            if !matches!(w.k, K::Word | K::Quoted | K::Str) || !w.text.eq_ignore_ascii_case("rowid") {
                return Err(Error::Sql(format!("unknown table option: {}", &sql[w.start..w.end])));
            }
            def.without_rowid = true;
        } else if matches!(t.k, K::Word | K::Quoted | K::Str) {
            p.pos += 1;
            if !t.text.eq_ignore_ascii_case("strict") {
                return Err(Error::Sql(format!("unknown table option: {}", &sql[t.start..t.end])));
            }
            def.strict = true;
        } else {
            return Err(p.syntax());
        }
        if !p.eat_op(",") {
            break;
        }
    }
    while p.eat_op(";") {}
    if p.peek().k != K::End {
        return Err(p.syntax());
    }
    Ok(def)
}

/// The words that start a table constraint (tcons).
const TABLE_CONS: &[&str] = &["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"];
/// The words that end a column's type (they start a column constraint).
const TYPE_ENDS: &[&str] = &["CONSTRAINT", "PRIMARY", "NOT", "NULL", "UNIQUE", "CHECK", "DEFAULT", "COLLATE", "REFERENCES", "GENERATED", "AS", "DEFERRABLE"];

impl Parser<'_> {
    /// A name in a table's definition: any word (SQLite's keywords that fall back to names are
    /// many), a quoted name or a string.
    fn def_name(&mut self) -> Result<String> {
        if matches!(self.peek().k, K::Word | K::Quoted | K::Str) {
            Ok(self.next().text)
        } else {
            Err(self.syntax())
        }
    }

    /// columnname carglist.
    fn column_def(&mut self) -> Result<ColumnDef> {
        let name = self.def_name()?;
        // typetoken: names, then perhaps ( signed [, signed] ).
        let mut type_name = None;
        let first = self.pos;
        while matches!(self.peek().k, K::Word | K::Quoted | K::Str) && !TYPE_ENDS.iter().any(|k| self.is_kw(k)) {
            self.pos += 1;
        }
        if self.pos > first {
            if self.eat_op("(") {
                self.signed()?;
                if self.eat_op(",") {
                    self.signed()?;
                }
                self.expect_op(")")?;
            }
            let text = &self.sql[self.toks[first].start..self.toks[self.pos - 1].end];
            type_name = Some(if self.pos == first + 1 && matches!(self.toks[first].k, K::Quoted | K::Str) { self.toks[first].text.clone() } else { text.to_string() });
        }
        let mut cons = Vec::new();
        loop {
            if self.eat_kw("CONSTRAINT") {
                self.name()?;
            } else if self.eat_kw("DEFAULT") {
                let t = self.peek().clone();
                let word = |w: &str| t.k == K::Word && t.text.eq_ignore_ascii_case(w);
                if self.eat_op("(") {
                    let expr = self.expr()?;
                    self.expect_op(")")?;
                    cons.push(ColCons::Default { expr, literal: false });
                } else if self.is_op("+") || self.is_op("-") {
                    // DEFAULT PLUS term / DEFAULT MINUS term (parse.y): a number, a string, a
                    // blob, NULL or CURRENT_*; the plus dropped, the minus a negation.
                    let neg = self.next().text == "-";
                    let n = self.peek().clone();
                    let nw = |w: &str| n.k == K::Word && n.text.eq_ignore_ascii_case(w);
                    let term = if n.k == K::Num {
                        self.pos += 1;
                        Expr::Lit(number(&n.text)?)
                    } else if matches!(n.k, K::Str | K::Blob(_)) || ["NULL", "CURRENT_TIME", "CURRENT_DATE", "CURRENT_TIMESTAMP"].iter().any(|w| nw(w)) {
                        self.primary()?
                    } else {
                        return Err(self.syntax());
                    };
                    let expr = if neg { Expr::Unary(UnOp::Neg, Box::new(term)) } else { term };
                    cons.push(ColCons::Default { expr, literal: true });
                } else if matches!(t.k, K::Num | K::Str | K::Blob(_)) || ["NULL", "CURRENT_TIME", "CURRENT_DATE", "CURRENT_TIMESTAMP", "TRUE", "FALSE"].iter().any(|w| word(w)) {
                    let expr = self.primary()?;
                    cons.push(ColCons::Default { expr, literal: true });
                } else if t.k == K::Quoted || (t.k == K::Word && !TYPE_ENDS.iter().any(|w| word(w))) {
                    // DEFAULT id: the name is a string.
                    self.pos += 1;
                    cons.push(ColCons::Default { expr: Expr::Lit(Value::Text(t.text)), literal: true });
                } else {
                    return Err(self.syntax());
                }
            } else if self.eat_kw("NULL") {
                self.onconf()?;
            } else if self.eat_kw("NOT") {
                if self.eat_kw("NULL") {
                    self.onconf()?;
                } else if self.eat_kw("DEFERRABLE") {
                    self.deferred()?;
                } else {
                    return Err(self.syntax());
                }
            } else if self.eat_kw("PRIMARY") {
                self.expect_kw("KEY")?;
                let desc = self.eat_kw("DESC");
                if !desc {
                    self.eat_kw("ASC");
                }
                self.onconf()?;
                let autoinc = self.eat_kw("AUTOINCREMENT");
                cons.push(ColCons::PrimaryKey { desc, autoinc });
            } else if self.eat_kw("UNIQUE") {
                self.onconf()?;
                cons.push(ColCons::Unique);
            } else if self.eat_kw("CHECK") {
                let (expr, text) = self.paren_expr()?;
                cons.push(ColCons::Check(expr, text));
            } else if self.eat_kw("REFERENCES") {
                let parent = self.peek().clone();
                self.name()?;
                let parent_cols = self.eidlist_opt()?;
                self.refargs()?;
                cons.push(ColCons::References { parent: self.sql[parent.start..parent.end].to_string(), parent_cols });
            } else if self.eat_kw("DEFERRABLE") {
                self.deferred()?;
            } else if self.eat_kw("COLLATE") {
                let t = self.peek().clone();
                if !matches!(t.k, K::Word | K::Quoted | K::Str) {
                    return Err(self.syntax());
                }
                self.pos += 1;
                cons.push(ColCons::Collate(t.text));
            } else if self.is_kw("GENERATED") || self.is_kw("AS") {
                if self.eat_kw("GENERATED") {
                    self.expect_kw("ALWAYS")?;
                }
                self.expect_kw("AS")?;
                let (expr, text) = self.paren_expr()?;
                let kind = if self.peek().k == K::Word && !TYPE_ENDS.iter().any(|k| self.is_kw(k)) { Some(self.next().text) } else { None };
                cons.push(ColCons::Generated { expr, text, kind });
            } else {
                break;
            }
        }
        // A column ends at "," or ")" in CREATE TABLE, at the statement's end in ADD COLUMN.
        if !(self.is_op(",") || self.is_op(")") || self.is_op(";") || self.peek().k == K::End) {
            return Err(self.syntax());
        }
        Ok(ColumnDef { name, type_name, cons })
    }

    /// One table constraint (tcons).
    fn table_cons(&mut self, out: &mut Vec<TableCons>) -> Result<()> {
        if self.eat_kw("CONSTRAINT") {
            self.name()?;
            return Ok(());
        }
        if self.eat_kw("PRIMARY") {
            self.expect_kw("KEY")?;
            self.expect_op("(")?;
            let terms = self.sortlist()?;
            let autoinc = self.eat_kw("AUTOINCREMENT");
            self.expect_op(")")?;
            self.onconf()?;
            out.push(TableCons::PrimaryKey { terms, autoinc });
        } else if self.eat_kw("UNIQUE") {
            self.expect_op("(")?;
            let terms = self.sortlist()?;
            self.expect_op(")")?;
            self.onconf()?;
            out.push(TableCons::Unique { terms });
        } else if self.eat_kw("CHECK") {
            let (expr, text) = self.paren_expr()?;
            self.onconf()?;
            out.push(TableCons::Check(expr, text));
        } else if self.eat_kw("FOREIGN") {
            self.expect_kw("KEY")?;
            self.expect_op("(")?;
            let cols = self.eidlist()?;
            self.expect_op(")")?;
            self.expect_kw("REFERENCES")?;
            self.name()?;
            let parent_cols = self.eidlist_opt()?;
            self.refargs()?;
            if self.is_kw("NOT") && self.is_kw_at(1, "DEFERRABLE") {
                self.pos += 2;
                self.deferred()?;
            } else if self.eat_kw("DEFERRABLE") {
                self.deferred()?;
            }
            out.push(TableCons::ForeignKey { cols, parent_cols });
        } else {
            return Err(self.syntax());
        }
        Ok(())
    }

    /// `( expr )` and the expression's text.
    fn paren_expr(&mut self) -> Result<(Expr, String)> {
        self.expect_op("(")?;
        let start = self.peek().start;
        let expr = self.expr()?;
        let end = self.toks[self.pos - 1].end;
        self.expect_op(")")?;
        Ok((expr, self.sql[start..end].to_string()))
    }

    /// signed: [+|-] number.
    fn signed(&mut self) -> Result<()> {
        if !self.eat_op("+") {
            self.eat_op("-");
        }
        if self.peek().k != K::Num {
            return Err(self.syntax());
        }
        self.pos += 1;
        Ok(())
    }

    /// onconf: [ON CONFLICT ROLLBACK | ABORT | FAIL | IGNORE | REPLACE].
    fn onconf(&mut self) -> Result<()> {
        if self.eat_kw("ON") {
            self.expect_kw("CONFLICT")?;
            if !["ROLLBACK", "ABORT", "FAIL", "IGNORE", "REPLACE"].iter().any(|k| self.eat_kw(k)) {
                return Err(self.syntax());
            }
        }
        Ok(())
    }

    /// init_deferred_pred_opt: [INITIALLY DEFERRED | INITIALLY IMMEDIATE].
    fn deferred(&mut self) -> Result<()> {
        if self.eat_kw("INITIALLY") && !self.eat_kw("DEFERRED") {
            self.expect_kw("IMMEDIATE")?;
        }
        Ok(())
    }

    /// refargs: MATCH nm, ON DELETE | UPDATE | INSERT refact, any number.
    fn refargs(&mut self) -> Result<()> {
        loop {
            if self.eat_kw("MATCH") {
                self.name()?;
            } else if self.is_kw("ON") && !self.is_kw_at(1, "CONFLICT") {
                self.pos += 1;
                if !["DELETE", "UPDATE", "INSERT"].iter().any(|k| self.eat_kw(k)) {
                    return Err(self.syntax());
                }
                if self.eat_kw("SET") {
                    if !self.eat_kw("NULL") {
                        self.expect_kw("DEFAULT")?;
                    }
                } else if self.eat_kw("NO") {
                    self.expect_kw("ACTION")?;
                } else if !self.eat_kw("CASCADE") {
                    self.expect_kw("RESTRICT")?;
                }
            } else {
                return Ok(());
            }
        }
    }

    /// eidlist_opt: [( nm [COLLATE ids] [ASC | DESC], ... )].
    fn eidlist_opt(&mut self) -> Result<Vec<String>> {
        if !self.eat_op("(") {
            return Ok(Vec::new());
        }
        let l = self.eidlist()?;
        self.expect_op(")")?;
        Ok(l)
    }

    fn eidlist(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        loop {
            out.push(self.def_name()?);
            if self.eat_kw("COLLATE") {
                self.next();
            }
            if !self.eat_kw("ASC") {
                self.eat_kw("DESC");
            }
            if !self.eat_op(",") {
                return Ok(out);
            }
        }
    }

    /// sortlist: expr [ASC | DESC], ...
    fn sortlist(&mut self) -> Result<Vec<IndexedTerm>> {
        let mut out = Vec::new();
        loop {
            let expr = self.expr()?;
            if !self.eat_kw("DESC") {
                self.eat_kw("ASC");
            }
            out.push(IndexedTerm { expr });
            if !self.eat_op(",") {
                return Ok(out);
            }
        }
    }
}

/// A view's column names (if given) and its SELECT, from `CREATE VIEW name [(cols)] AS select`.
pub fn parse_view(sql: &str) -> Result<(Vec<String>, Select)> {
    let mut p = Parser { sql, toks: tokenize(sql)?, pos: 0, params: 0, named: Vec::new(), windows: Vec::new(), nest: 0, depth: 0, qualified: Vec::new() };
    p.expect_kw("CREATE")?;
    if !p.eat_kw("TEMP") {
        p.eat_kw("TEMPORARY");
    }
    p.expect_kw("VIEW")?;
    if p.eat_kw("IF") {
        p.expect_kw("NOT")?;
        p.expect_kw("EXISTS")?;
    }
    p.name()?;
    if p.eat_op(".") {
        p.name()?;
    }
    let mut cols = Vec::new();
    if p.eat_op("(") {
        loop {
            cols.push(p.name()?);
            if !p.eat_op(",") {
                break;
            }
        }
        p.expect_op(")")?;
    }
    p.expect_kw("AS")?;
    let sel = p.select()?;
    Ok((cols, sel))
}

/// An expression tree's height as SQLite counts it (sqlite3ExprCheckHeight): a leaf is 1, a node
/// one more than its tallest child; parentheses are no node; a subquery counts 1 here (its own
/// expressions are measured as they are parsed). Counting stops `cap` levels down, so the walk is
/// never deeper than that whatever the tree.
fn height(e: &Expr, cap: usize) -> usize {
    if cap <= 1 {
        return 1;
    }
    let h = |x: &Expr| height(x, cap - 1);
    let most = |xs: &[Expr]| xs.iter().map(h).max().unwrap_or(0);
    1 + match e {
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) | Expr::InSelect { e: a, .. } => h(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => h(a).max(h(b)),
        Expr::Between { e, lo, hi, .. } => h(e).max(h(lo)).max(h(hi)),
        Expr::InList { e, list, .. } => h(e).max(most(list)),
        Expr::Like { e, pat, esc, .. } => h(e).max(h(pat)).max(esc.as_deref().map_or(0, h)),
        Expr::Case { base, whens, otherwise } => {
            let w = whens.iter().map(|(a, b)| h(a).max(h(b))).max().unwrap_or(0);
            w.max(base.as_deref().map_or(0, h)).max(otherwise.as_deref().map_or(0, h))
        }
        Expr::Func { args, .. } | Expr::Row(args) => most(args),
        Expr::Window { func, filter, .. } => h(func).max(filter.as_deref().map_or(0, h)),
        _ => 0,
    }
}

pub(crate) fn number(text: &str) -> Result<Value> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        if hex.is_empty() || hex.len() > 16 {
            return Err(Error::Sql(format!("hex literal too big: {text}")));
        }
        return Ok(Value::Integer(u64::from_str_radix(hex, 16).map_err(|_| Error::Sql(format!("malformed hex literal {text}")))? as i64));
    }
    if !text.contains(['.', 'e', 'E']) {
        if let Ok(i) = text.parse::<i64>() {
            return Ok(Value::Integer(i));
        }
    }
    text.parse::<f64>().map(Value::Real).map_err(|_| Error::Sql(format!("malformed number {text}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script split as sqlite3_prepare's tail walks it: not at a `;` in a string, a comment or a
    /// trigger's body.
    #[test]
    fn a_script_is_split_into_its_statements() {
        let sql = "CREATE TABLE t (a); -- one; two
INSERT INTO t VALUES (';');;
CREATE TRIGGER r AFTER INSERT ON t BEGIN DELETE FROM t; SELECT 1; END ;  SELECT a FROM t";
        assert_eq!(statement_texts(sql).unwrap(), ["CREATE TABLE t (a)", "INSERT INTO t VALUES (';')", "CREATE TRIGGER r AFTER INSERT ON t BEGIN DELETE FROM t; SELECT 1; END", "SELECT a FROM t"]);
        assert!(statement_texts("  ; ;").unwrap().is_empty());
        assert!(statement_texts("SELECT 1; SELEC 2").is_err());
    }

    #[test]
    fn parses_what_programs_write() {
        for sql in [
            "SELECT * FROM t",
            "select a, b as x, c y from t where a > 1 and not b like 'x%' order by 2 desc limit 10 offset 5",
            "SELECT `ชื่อ`, [ราคา] FROM `สินค้า` LIMIT 20, 10",
            "SELECT count(*), sum(DISTINCT x) FROM t GROUP BY y HAVING count(*) > 1",
            "SELECT t.*, u.name FROM t LEFT JOIN u ON u.id = t.uid JOIN v USING (k)",
            "SELECT CASE WHEN a IS NULL THEN 'none' ELSE a END, CAST(b AS VARCHAR(10)) FROM t",
            "SELECT * FROM t WHERE a IN (1, 2, 3) AND b NOT IN (SELECT x FROM u) AND EXISTS (SELECT 1)",
            "SELECT a FROM t UNION SELECT b FROM u ORDER BY 1",
            "WITH c AS (SELECT 1 AS n) SELECT n FROM c",
            "VALUES (1, 'a'), (2, 'b')",
            "SELECT x BETWEEN 1 AND 5 AND y IS NOT DISTINCT FROM z, a <=> b FROM t",
            "SELECT ?, ?3, :name, :name FROM t",
            "SHOW TABLES",
            "DESCRIBE customers",
        ] {
            parse(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
    }

    #[test]
    fn errors_name_the_place() {
        let e = parse("SELECT FROM WHERE").unwrap_err().to_string();
        assert!(e.contains("syntax error"), "{e}");
        assert!(parse("SELECT 1 +").unwrap_err().to_string().contains("incomplete"));
    }
}

fn misused() -> Error {
    Error::Sql("row value misused".into())
}

/// A row value's parts: those of `(a, b)`, or for a subquery each of its columns as a scalar
/// subquery of its own. A plain expression is a row of one.
fn row_parts(e: Expr, n: usize) -> Result<Vec<Expr>> {
    let parts = match e {
        Expr::Row(p) => p,
        // A subquery of another number of columns (its last SELECT's, which SQLite counts).
        Expr::Subquery(sel) if result_count(&sel).is_some_and(|k| k != n) => return Err(misused()),
        Expr::Subquery(sel) => {
            let sel = name_columns(*sel)?;
            (0..n).map(|i| Expr::Subquery(Box::new(pick_column(sel.clone(), i)))).collect()
        }
        e if n == 1 => vec![e],
        _ => return Err(misused()),
    };
    if parts.len() != n {
        return Err(misused());
    }
    Ok(parts)
}

/// How many columns a SELECT gives, when its text says (no `*`).
fn result_count(sel: &Select) -> Option<usize> {
    match sel.rest.last().map_or(&sel.first, |r| &r.1) {
        Core::Values(rows) => rows.first().map(Vec::len),
        Core::Select { cols, .. } => cols.iter().all(|c| matches!(c, ResultCol::Expr(..))).then_some(cols.len()),
    }
}

/// A subquery's result columns named `_rv0`, `_rv1` ... (to be picked from outside).
fn name_columns(mut sel: Select) -> Result<Select> {
    let Core::Select { cols, .. } = &mut sel.first else { return Err(Error::Unsupported("a VALUES row subquery as a row value".into())) };
    for (i, c) in cols.iter_mut().enumerate() {
        match c {
            ResultCol::Expr(_, alias, _) => *alias = Some(format!("_rv{i}")),
            _ => return Err(Error::Unsupported("SELECT * in a row value subquery".into())),
        }
    }
    Ok(sel)
}

/// `SELECT _rv<i> FROM (sel)`.
fn pick_column(sel: Select, i: usize) -> Select {
    Select {
        with: Vec::new(),
        first: Core::Select {
            distinct: false,
            cols: vec![ResultCol::Expr(Expr::Col { table: None, name: format!("_rv{i}"), dq: false }, None, String::new())],
            from: Some(From { first: Source::Sub { sel: Box::new(sel), alias: Some("_rv".into()) }, joins: Vec::new() }),
            filter: None,
            group: Vec::new(),
            having: None,
        },
        rest: Vec::new(),
        order: Vec::new(),
        limit: None,
        offset: None,
    }
}

fn and(a: Expr, b: Expr) -> Expr {
    Expr::Bin(BinOp::And, Box::new(a), Box::new(b))
}

fn or(a: Expr, b: Expr) -> Expr {
    Expr::Bin(BinOp::Or, Box::new(a), Box::new(b))
}

/// `l op r`, with row values compared part by part as SQLite compares them (lang_expr.html,
/// "Row Value Comparisons"): `=` all parts equal, `<>` any different, and `<` `<=` `>` `>=`
/// decided by the first parts that differ. The NULLs come out as SQLite's do: unknown until a
/// part decides it.
fn compare_rows(op: BinOp, l: Expr, r: Expr) -> Result<Expr> {
    let n = match (&l, &r) {
        (Expr::Row(a), _) => a.len(),
        (_, Expr::Row(b)) => b.len(),
        _ => return Ok(Expr::Bin(op, Box::new(l), Box::new(r))),
    };
    let (a, b) = (row_parts(l, n)?, row_parts(r, n)?);
    let pair = |op: BinOp, i: usize| Expr::Bin(op, Box::new(a[i].clone()), Box::new(b[i].clone()));
    Ok(match op {
        BinOp::Eq => (1..n).fold(pair(BinOp::Eq, 0), |acc, i| and(acc, pair(BinOp::Eq, i))),
        BinOp::Ne => (1..n).fold(pair(BinOp::Ne, 0), |acc, i| or(acc, pair(BinOp::Ne, i))),
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let strict = if matches!(op, BinOp::Lt | BinOp::Le) { BinOp::Lt } else { BinOp::Gt };
            // From the last part back: last op, then (a_i strict b_i) OR (a_i = b_i AND rest).
            let mut e = pair(op, n - 1);
            for i in (0..n - 1).rev() {
                e = or(pair(strict, i), and(pair(BinOp::Eq, i), e));
            }
            e
        }
        _ => return Err(misused()),
    })
}

/// `l IS [NOT] r` for row values: IS for every part.
fn is_rows(l: Expr, r: Expr, not: bool) -> Result<Expr> {
    let n = match (&l, &r) {
        (Expr::Row(a), _) => a.len(),
        (_, Expr::Row(b)) => b.len(),
        _ => return Ok(Expr::Is { l: Box::new(l), r: Box::new(r), not }),
    };
    let (a, b) = (row_parts(l, n)?, row_parts(r, n)?);
    let is = |i: usize| Expr::Is { l: Box::new(a[i].clone()), r: Box::new(b[i].clone()), not: false };
    let all = (1..n).fold(is(0), |acc, i| and(acc, is(i)));
    Ok(if not { Expr::Unary(UnOp::Not, Box::new(all)) } else { all })
}
