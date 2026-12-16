//! SQL text into tokens, for both dialects: SQLite's, and MySQL's backquoted names.

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum K {
    /// A bare word: a keyword or a name.
    Word,
    /// A quoted name: "x", [x] or `x`.
    Quoted,
    Str,
    Num,
    Blob(Vec<u8>),
    /// `?`, `?3`, `:name`, `@name`, `$name`.
    Param,
    Op,
    End,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub k: K,
    /// The name or string without quotes, the number's text, or the operator.
    pub text: String,
    pub start: usize,
    pub end: usize,
}

const OPS: &[&str] = &["<=>", "->>", "||", "->", "<<", ">>", "<=", ">=", "==", "!=", "<>", "<", ">", "=", "+", "-", "*", "/", "%", "&", "|", "~", "(", ")", ",", ".", ";"];

pub fn tokenize(sql: &str) -> Result<Vec<Token>> {
    // SQLITE_MAX_SQL_LENGTH: SQL of more bytes is refused before it is read (sqlite3Prepare).
    if sql.len() > 1_000_000_000 {
        return Err(Error::Sql("statement too long".into()));
    }
    let b = sql.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let err = |at: usize, what: &str| Error::Sql(format!("{what} at offset {at}"));
    while i < b.len() {
        let c = b[i];
        let start = i;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        let quoted = |i: &mut usize, close: u8| -> Result<String> {
            let mut v = Vec::new();
            *i += 1;
            loop {
                match b.get(*i) {
                    None => return Err(err(start, &format!("unrecognized token: \"{}\"", &sql[start..]))),
                    Some(&ch) if ch == close => {
                        if close != b']' && b.get(*i + 1) == Some(&close) {
                            v.push(close);
                            *i += 2;
                        } else {
                            *i += 1;
                            return Ok(String::from_utf8(v).expect("split at ASCII quotes"));
                        }
                    }
                    Some(&ch) => {
                        v.push(ch);
                        *i += 1;
                    }
                }
            }
        };
        let (k, text) = match c {
            b'\'' => (K::Str, quoted(&mut i, b'\'')?),
            b'"' => (K::Quoted, quoted(&mut i, b'"')?),
            b'`' => (K::Quoted, quoted(&mut i, b'`')?),
            b'[' => (K::Quoted, quoted(&mut i, b']')?),
            b'x' | b'X' if b.get(i + 1) == Some(&b'\'') => {
                i += 1;
                let hex = quoted(&mut i, b'\'')?;
                if hex.len() % 2 != 0 || !hex.bytes().all(|h| h.is_ascii_hexdigit()) {
                    return Err(err(start, &format!("unrecognized token: \"{}\"", &sql[start..i])));
                }
                let bytes = (0..hex.len()).step_by(2).map(|k| u8::from_str_radix(&hex[k..k + 2], 16).expect("hex")).collect();
                (K::Blob(bytes), hex)
            }
            b'0'..=b'9' | b'.' if c != b'.' || b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) => {
                // A `_` between two digits separates them and is not part of the number (SQLite
                // 3.46+: 1_000 is 1000, 0x1_0 is 16).
                let sep = |i: usize, digit: fn(&u8) -> bool| b[i] == b'_' && i > start && digit(&b[i - 1]) && b.get(i + 1).is_some_and(digit);
                if c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X')) {
                    i += 2;
                    while i < b.len() && (b[i].is_ascii_hexdigit() || sep(i, u8::is_ascii_hexdigit)) {
                        i += 1;
                    }
                } else {
                    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || sep(i, u8::is_ascii_digit)) {
                        i += 1;
                    }
                    if matches!(b.get(i), Some(b'e' | b'E')) {
                        let mut j = i + 1;
                        if matches!(b.get(j), Some(b'+' | b'-')) {
                            j += 1;
                        }
                        if b.get(j).is_some_and(|d| d.is_ascii_digit()) {
                            i = j;
                            while i < b.len() && (b[i].is_ascii_digit() || sep(i, u8::is_ascii_digit)) {
                                i += 1;
                            }
                        }
                    }
                }
                if i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
                    // The number and the name characters after it, as SQLite's tokenizer takes them.
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80) {
                        i += 1;
                    }
                    return Err(err(start, &format!("unrecognized token: \"{}\"", &sql[start..i])));
                }
                (K::Num, sql[start..i].replace('_', ""))
            }
            b'?' => {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                (K::Param, sql[start..i].to_string())
            }
            b':' | b'@' | b'$' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] >= 0x80) {
                    i += 1;
                }
                (K::Param, sql[start..i].to_string())
            }
            c if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80) {
                    i += 1;
                }
                (K::Word, sql[start..i].to_string())
            }
            _ => {
                let op = OPS.iter().find(|op| sql[i..].starts_with(**op)).ok_or_else(|| err(start, &format!("unrecognized token: \"{}\"", c as char)))?;
                i += op.len();
                (K::Op, op.to_string())
            }
        };
        out.push(Token { k, text, start, end: i });
    }
    out.push(Token { k: K::End, text: String::new(), start: sql.len(), end: sql.len() });
    Ok(out)
}

/// SQLite's keywords (sqlite.org/lang_keywords.html): a name that is one is written in quotes.
const KEYWORDS: &[&str] = &[
    "ABORT", "ACTION", "ADD", "AFTER", "ALL", "ALTER", "ALWAYS", "ANALYZE", "AND", "AS", "ASC", "ATTACH", "AUTOINCREMENT", "BEFORE", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE", "CAST",
    "CHECK", "COLLATE", "COLUMN", "COMMIT", "CONFLICT", "CONSTRAINT", "CREATE", "CROSS", "CURRENT", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "DATABASE", "DEFAULT", "DEFERRABLE",
    "DEFERRED", "DELETE", "DESC", "DETACH", "DISTINCT", "DO", "DROP", "EACH", "ELSE", "END", "ESCAPE", "EXCEPT", "EXCLUDE", "EXCLUSIVE", "EXISTS", "EXPLAIN", "FAIL", "FILTER", "FIRST",
    "FOLLOWING", "FOR", "FOREIGN", "FROM", "FULL", "GENERATED", "GLOB", "GROUP", "GROUPS", "HAVING", "IF", "IGNORE", "IMMEDIATE", "IN", "INDEX", "INDEXED", "INITIALLY", "INNER", "INSERT",
    "INSTEAD", "INTERSECT", "INTO", "IS", "ISNULL", "JOIN", "KEY", "LAST", "LEFT", "LIKE", "LIMIT", "MATCH", "MATERIALIZED", "NATURAL", "NO", "NOT", "NOTHING", "NOTNULL", "NULL", "NULLS",
    "OF", "OFFSET", "ON", "OR", "ORDER", "OTHERS", "OUTER", "OVER", "PARTITION", "PLAN", "PRAGMA", "PRECEDING", "PRIMARY", "QUERY", "RAISE", "RANGE", "RECURSIVE", "REFERENCES", "REGEXP",
    "REINDEX", "RELEASE", "RENAME", "REPLACE", "RESTRICT", "RETURNING", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SAVEPOINT", "SELECT", "SET", "TABLE", "TEMP", "TEMPORARY", "THEN", "TIES",
    "TO", "TRANSACTION", "TRIGGER", "UNBOUNDED", "UNION", "UNIQUE", "UPDATE", "USING", "VACUUM", "VALUES", "VIEW", "VIRTUAL", "WHEN", "WHERE", "WINDOW", "WITH", "WITHOUT",
];

pub(crate) fn is_keyword(w: &str) -> bool {
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(w))
}
