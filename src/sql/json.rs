//! JSON functions (sqlite.org/json1.html): json, json_valid, json_type, json_extract, -> and
//! ->>, json_array, json_object, json_array_length, json_quote, json_set / json_insert /
//! json_replace / json_remove, json_patch, and the aggregates json_group_array and
//! json_group_object.
//!
//! JSON is kept as text, as SQLite's json1 keeps it. A parsed value keeps each string and
//! number as written, so `json()` minifies without rewriting them, as SQLite does. A value one
//! JSON function hands straight to another (`json_object('a', json_array(1, 2))`) goes in as
//! JSON, not as a string: SQLite marks such values with a subtype. Here the compiler wraps
//! those arguments in `json_sub`, which marks the text with a leading NUL (see `SUB`).
//!
//! Not done: JSON5 input, JSONB (the binary form), json_each / json_tree (table-valued),
//! json_error_position, json_pretty.

use crate::error::{Error, Result};
use crate::sql::convert::{real_to_text, to_text};
use crate::value::Value;

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

fn malformed() -> Error {
    sql_err("malformed JSON")
}

/// The mark of a JSON value passed from one JSON function to another (SQLite's subtype).
pub(crate) const SUB: char = '\0';

/// The JSON functions, by name (with `->` and `->>`).
pub(crate) fn is_json(name: &str) -> bool {
    matches!(
        name,
        "json" | "json_valid" | "json_type" | "json_extract" | "->" | "->>" | "json_array" | "json_object" | "json_array_length" | "json_quote" | "json_set" | "json_insert" | "json_replace" | "json_remove" | "json_patch" | "json_sub"
    )
}

/// The JSON functions whose result is JSON (SQLite gives it the JSON subtype).
pub(crate) fn makes_json(name: &str) -> bool {
    matches!(name, "json" | "json_array" | "json_object" | "json_set" | "json_insert" | "json_replace" | "json_remove" | "json_patch" | "json_quote" | "->" | "json_group_array" | "json_group_object")
}

/// The JSON functions that take an argument as JSON when it comes from another JSON function.
pub(crate) fn takes_json(name: &str) -> bool {
    matches!(name, "json_array" | "json_object" | "json_set" | "json_insert" | "json_replace" | "json_quote" | "json_group_array" | "json_group_object")
}

#[derive(Clone, Debug)]
enum J {
    Null,
    True,
    False,
    /// The number as written.
    Num(String),
    /// The string as written between its quotes (escapes kept).
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<J> {
        if depth > 1000 {
            return Err(malformed());
        }
        self.ws();
        let c = *self.b.get(self.i).ok_or_else(malformed)?;
        match c {
            b'{' => {
                self.i += 1;
                let mut out = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(J::Obj(out));
                }
                loop {
                    self.ws();
                    if self.b.get(self.i) != Some(&b'"') {
                        return Err(malformed());
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return Err(malformed());
                    }
                    self.i += 1;
                    let v = self.value(depth + 1)?;
                    out.push((k, v));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(J::Obj(out));
                        }
                        _ => return Err(malformed()),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut out = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(J::Arr(out));
                }
                loop {
                    out.push(self.value(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(J::Arr(out));
                        }
                        _ => return Err(malformed()),
                    }
                }
            }
            b'"' => Ok(J::Str(self.string()?)),
            b't' if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(J::True)
            }
            b'f' if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(J::False)
            }
            b'n' if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(J::Null)
            }
            b'-' | b'0'..=b'9' => {
                let s = self.i;
                if self.b[self.i] == b'-' {
                    self.i += 1;
                }
                let digits = |p: &mut Self| {
                    let s = p.i;
                    while p.i < p.b.len() && p.b[p.i].is_ascii_digit() {
                        p.i += 1;
                    }
                    p.i > s
                };
                if !digits(self) {
                    return Err(malformed());
                }
                if self.b.get(self.i) == Some(&b'.') {
                    self.i += 1;
                    if !digits(self) {
                        return Err(malformed());
                    }
                }
                if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
                    self.i += 1;
                    if matches!(self.b.get(self.i), Some(b'+' | b'-')) {
                        self.i += 1;
                    }
                    if !digits(self) {
                        return Err(malformed());
                    }
                }
                Ok(J::Num(String::from_utf8_lossy(&self.b[s..self.i]).into_owned()))
            }
            _ => Err(malformed()),
        }
    }

    /// A string's text between its quotes, as written (escapes checked, kept).
    fn string(&mut self) -> Result<String> {
        self.i += 1;
        let s = self.i;
        loop {
            match *self.b.get(self.i).ok_or_else(malformed)? {
                b'"' => {
                    let t = String::from_utf8_lossy(&self.b[s..self.i]).into_owned();
                    self.i += 1;
                    return Ok(t);
                }
                b'\\' => {
                    match self.b.get(self.i + 1) {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.i += 2,
                        Some(b'u') if self.b.len() >= self.i + 6 && self.b[self.i + 2..self.i + 6].iter().all(u8::is_ascii_hexdigit) => self.i += 6,
                        _ => return Err(malformed()),
                    }
                }
                c if c < 0x20 => return Err(malformed()),
                _ => self.i += 1,
            }
        }
    }
}

fn parse(text: &str) -> Result<J> {
    let mut p = P { b: text.as_bytes(), i: 0 };
    let v = p.value(0)?;
    p.ws();
    if p.i != p.b.len() {
        return Err(malformed());
    }
    Ok(v)
}

/// The JSON an argument holds: text parsed (a marked one too), a number as its text.
fn arg_json(v: &Value) -> Result<Option<J>> {
    Ok(match v {
        Value::Null => None,
        Value::Text(t) => Some(parse(t.strip_prefix(SUB).unwrap_or(t))?),
        Value::Integer(_) | Value::Real(_) => Some(parse(&to_text(v).unwrap_or_default())?),
        Value::Blob(_) => return Err(Error::Unsupported("JSONB, the binary JSON (a later stage)".into())),
    })
}

/// A JSON string's text decoded.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                let mut cp = u32::from_str_radix(&hex, 16).unwrap_or(0xfffd);
                // A surrogate pair.
                if (0xd800..0xdc00).contains(&cp) {
                    let mut look = it.clone();
                    if look.next() == Some('\\') && look.next() == Some('u') {
                        let lo: String = look.by_ref().take(4).collect();
                        if let Ok(lo) = u32::from_str_radix(&lo, 16) {
                            if (0xdc00..0xe000).contains(&lo) {
                                cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
                                it = look;
                            }
                        }
                    }
                }
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            }
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// Text as a JSON string, escaped as SQLite escapes it.
fn quote_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write(j: &J, out: &mut String) {
    match j {
        J::Null => out.push_str("null"),
        J::True => out.push_str("true"),
        J::False => out.push_str("false"),
        J::Num(n) => out.push_str(n),
        J::Str(s) => {
            out.push('"');
            out.push_str(s);
            out.push('"');
        }
        J::Arr(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(v, out);
            }
            out.push(']');
        }
        J::Obj(o) => {
            out.push('{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                out.push_str(k);
                out.push('"');
                out.push(':');
                write(v, out);
            }
            out.push('}');
        }
    }
}

fn text(j: &J) -> String {
    let mut s = String::new();
    write(j, &mut s);
    s
}

/// A value going into JSON: a marked JSON argument as JSON, else as SQL gives it (text as a
/// string, a number as itself, NULL as null).
fn from_sql(v: &Value) -> Result<J> {
    Ok(match v {
        Value::Null => J::Null,
        Value::Integer(i) => J::Num(i.to_string()),
        Value::Real(r) => {
            if r.is_finite() {
                J::Num(real_to_text(*r))
            } else if r.is_nan() {
                J::Null
            } else {
                J::Num(if *r > 0.0 { "9.0e+999".into() } else { "-9.0e+999".into() })
            }
        }
        Value::Text(t) => match t.strip_prefix(SUB) {
            Some(json) => parse(json)?,
            None => {
                let mut s = String::new();
                quote_str(t, &mut s);
                J::Str(s[1..s.len() - 1].to_string())
            }
        },
        Value::Blob(_) => return Err(sql_err("JSON cannot hold BLOB values")),
    })
}

/// A JSON value as SQL gives it back: null NULL, true 1, false 0, numbers as numbers, a string
/// decoded, an array or object as JSON text.
fn to_sql(j: &J) -> Value {
    match j {
        J::Null => Value::Null,
        J::True => Value::Integer(1),
        J::False => Value::Integer(0),
        J::Num(n) => {
            if !n.contains(['.', 'e', 'E']) {
                if let Ok(i) = n.parse::<i64>() {
                    return Value::Integer(i);
                }
            }
            Value::Real(n.parse().unwrap_or(0.0))
        }
        J::Str(s) => Value::Text(unescape(s)),
        J::Arr(_) | J::Obj(_) => Value::Text(text(j)),
    }
}

fn type_name(j: &J) -> &'static str {
    match j {
        J::Null => "null",
        J::True => "true",
        J::False => "false",
        J::Num(n) if !n.contains(['.', 'e', 'E']) && n.parse::<i64>().is_ok() => "integer",
        J::Num(_) => "real",
        J::Str(_) => "text",
        J::Arr(_) => "array",
        J::Obj(_) => "object",
    }
}

#[derive(Clone, Debug)]
enum Step {
    Key(String),
    /// From the start, or (`from_end`) `#-N` from the end; `[#]` is one past the end.
    Index(usize, bool),
}

fn bad_path(p: &str) -> Error {
    sql_err(format!("bad JSON path: '{p}'"))
}

fn parse_path(p: &str) -> Result<Vec<Step>> {
    let b = p.as_bytes();
    if b.first() != Some(&b'$') {
        return Err(bad_path(p));
    }
    let mut i = 1;
    let mut out = Vec::new();
    while i < b.len() {
        match b[i] {
            b'.' => {
                i += 1;
                if b.get(i) == Some(&b'"') {
                    let s = i + 1;
                    let e = p[s..].find('"').ok_or_else(|| bad_path(p))? + s;
                    out.push(Step::Key(p[s..e].to_string()));
                    i = e + 1;
                } else {
                    let s = i;
                    while i < b.len() && b[i] != b'.' && b[i] != b'[' {
                        i += 1;
                    }
                    if i == s {
                        return Err(bad_path(p));
                    }
                    out.push(Step::Key(p[s..i].to_string()));
                }
            }
            b'[' => {
                let e = p[i..].find(']').ok_or_else(|| bad_path(p))? + i;
                let inner = p[i + 1..e].trim();
                if let Some(rest) = inner.strip_prefix('#') {
                    let rest = rest.trim();
                    let n = if rest.is_empty() { 0 } else { rest.strip_prefix('-').and_then(|r| r.trim().parse().ok()).ok_or_else(|| bad_path(p))? };
                    out.push(Step::Index(n, true));
                } else {
                    out.push(Step::Index(inner.parse().map_err(|_| bad_path(p))?, false));
                }
                i = e + 1;
            }
            _ => return Err(bad_path(p)),
        }
    }
    Ok(out)
}

/// The key as stored (its text between quotes) against a path's key.
fn key_is(stored: &str, want: &str) -> bool {
    stored == want || unescape(stored) == want
}

fn lookup<'a>(j: &'a J, path: &[Step]) -> Option<&'a J> {
    let Some((first, rest)) = path.split_first() else { return Some(j) };
    match (first, j) {
        (Step::Key(k), J::Obj(o)) => o.iter().rev().find(|(x, _)| key_is(x, k)).and_then(|(_, v)| lookup(v, rest)),
        (Step::Index(n, from_end), J::Arr(a)) => {
            let at = if *from_end { a.len().checked_sub(*n)? } else { *n };
            a.get(at).and_then(|v| lookup(v, rest))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Set,
    Insert,
    Replace,
    Remove,
}

/// A value made for a path that isn't there yet (json_set / json_insert make what is missing).
fn made_for(path: &[Step], v: J) -> Option<J> {
    let Some((first, rest)) = path.split_first() else { return Some(v) };
    let inner = made_for(rest, v)?;
    match first {
        Step::Key(k) => Some(J::Obj(vec![(k.clone(), inner)])),
        Step::Index(0, true) | Step::Index(0, false) => Some(J::Arr(vec![inner])),
        _ => None,
    }
}

/// Applies one edit at `path`. False for a json_remove of the whole value (it is then NULL).
fn edit(j: &mut J, path: &[Step], v: Option<&J>, how: Edit) -> bool {
    let Some((first, rest)) = path.split_first() else {
        match how {
            Edit::Remove => return false,
            Edit::Set | Edit::Replace => *j = v.expect("a value").clone(),
            Edit::Insert => {}
        }
        return true;
    };
    match (first, j) {
        (Step::Key(k), J::Obj(o)) => {
            if let Some(at) = o.iter().rposition(|(x, _)| key_is(x, k)) {
                if rest.is_empty() && how == Edit::Remove {
                    o.remove(at);
                } else {
                    edit(&mut o[at].1, rest, v, how);
                }
            } else if matches!(how, Edit::Set | Edit::Insert) {
                if let Some(nv) = made_for(rest, v.expect("a value").clone()) {
                    let mut s = String::new();
                    quote_str(k, &mut s);
                    o.push((s[1..s.len() - 1].to_string(), nv));
                }
            }
        }
        (Step::Index(n, from_end), J::Arr(a)) => {
            let at = if *from_end { a.len().checked_sub(*n) } else { Some(*n) };
            match at {
                Some(at) if at < a.len() => {
                    if rest.is_empty() && how == Edit::Remove {
                        a.remove(at);
                    } else {
                        edit(&mut a[at], rest, v, how);
                    }
                }
                Some(at) if at == a.len() && matches!(how, Edit::Set | Edit::Insert) => {
                    if let Some(nv) = made_for(rest, v.expect("a value").clone()) {
                        a.push(nv);
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
    true
}

/// RFC 7396 merge patch, as json_patch applies it.
fn patch(target: J, p: &J) -> J {
    let J::Obj(po) = p else { return p.clone() };
    let mut t = match target {
        J::Obj(o) => o,
        _ => Vec::new(),
    };
    for (k, v) in po {
        let at = t.iter().position(|(x, _)| key_is(x, &unescape(k)));
        match (v, at) {
            (J::Null, Some(i)) => {
                t.remove(i);
            }
            (J::Null, None) => {}
            (v, Some(i)) => {
                let old = std::mem::replace(&mut t[i].1, J::Null);
                t[i].1 = patch(old, v);
            }
            (v, None) => t.push((k.clone(), patch(J::Null, v))),
        }
    }
    J::Obj(t)
}

fn arity(name: &str, n: usize, ok: bool) -> Result<()> {
    let _ = n;
    if ok {
        Ok(())
    } else {
        Err(sql_err(format!("wrong number of arguments to function {name}()")))
    }
}

/// The path text of `->` / `->>`'s right side: a path, a key, or an array index.
fn arrow_path(v: &Value) -> Result<Option<String>> {
    Ok(match v {
        Value::Null => None,
        // A negative number counts from the end, as `$[#-N]` (SQLite 3.54).
        Value::Integer(i) if *i < 0 => Some(format!("$[#{i}]")),
        Value::Integer(i) => Some(format!("$[{i}]")),
        Value::Text(t) if t.starts_with('$') => Some(t.clone()),
        Value::Text(t) => Some(format!("$.\"{t}\"")),
        v => Some(format!("$.\"{}\"", to_text(v).unwrap_or_default())),
    })
}

/// Whether a value is SQL text (not marked JSON).
fn is_plain_text(v: &Value) -> bool {
    matches!(v, Value::Text(t) if !t.starts_with(SUB))
}

pub(crate) fn call(name: &str, a: &[Value]) -> Result<Value> {
    Ok(match name {
        // An argument from another JSON function, marked (see SUB).
        "json_sub" => match &a[0] {
            Value::Text(t) if !t.starts_with(SUB) => Value::Text(format!("{SUB}{t}")),
            v => v.clone(),
        },
        "json" => {
            arity(name, a.len(), a.len() == 1)?;
            match arg_json(&a[0])? {
                Some(j) => Value::Text(text(&j)),
                None => Value::Null,
            }
        }
        "json_valid" => {
            arity(name, a.len(), a.len() == 1 || a.len() == 2)?;
            match &a[0] {
                Value::Null => Value::Null,
                Value::Text(t) => Value::Integer(parse(t.strip_prefix(SUB).unwrap_or(t)).is_ok() as i64),
                Value::Integer(_) | Value::Real(_) => Value::Integer(1),
                Value::Blob(_) => Value::Integer(0),
            }
        }
        "json_type" => {
            arity(name, a.len(), a.len() == 1 || a.len() == 2)?;
            let Some(j) = arg_json(&a[0])? else { return Ok(Value::Null) };
            let path = match a.get(1) {
                None => Vec::new(),
                Some(Value::Null) => return Ok(Value::Null),
                Some(p) => parse_path(&to_text(p).unwrap_or_default())?,
            };
            lookup(&j, &path).map_or(Value::Null, |v| Value::Text(type_name(v).into()))
        }
        "json_extract" => {
            arity(name, a.len(), a.len() >= 2)?;
            let Some(j) = arg_json(&a[0])? else { return Ok(Value::Null) };
            if a.len() == 2 {
                if matches!(a[1], Value::Null) {
                    return Ok(Value::Null);
                }
                let path = parse_path(&to_text(&a[1]).unwrap_or_default())?;
                return Ok(lookup(&j, &path).map_or(Value::Null, to_sql));
            }
            // Several paths: a JSON array of what each finds.
            let mut out = Vec::new();
            for p in &a[1..] {
                if matches!(p, Value::Null) {
                    return Ok(Value::Null);
                }
                let path = parse_path(&to_text(p).unwrap_or_default())?;
                out.push(lookup(&j, &path).cloned().unwrap_or(J::Null));
            }
            Value::Text(text(&J::Arr(out)))
        }
        "->" | "->>" => {
            let Some(j) = arg_json(&a[0])? else { return Ok(Value::Null) };
            let Some(p) = arrow_path(&a[1])? else { return Ok(Value::Null) };
            let path = parse_path(&p)?;
            match lookup(&j, &path) {
                None => Value::Null,
                Some(v) if name == "->" => Value::Text(text(v)),
                Some(v) => to_sql(v),
            }
        }
        "json_array" => {
            let items = a.iter().map(from_sql).collect::<Result<Vec<_>>>()?;
            Value::Text(text(&J::Arr(items)))
        }
        "json_object" => {
            if !a.len().is_multiple_of(2) {
                return Err(sql_err("json_object() requires an even number of arguments"));
            }
            let mut o = Vec::new();
            for kv in a.chunks(2) {
                if !is_plain_text(&kv[0]) {
                    return Err(sql_err("json_object() labels must be TEXT"));
                }
                let mut s = String::new();
                quote_str(&to_text(&kv[0]).unwrap_or_default(), &mut s);
                o.push((s[1..s.len() - 1].to_string(), from_sql(&kv[1])?));
            }
            Value::Text(text(&J::Obj(o)))
        }
        "json_array_length" => {
            arity(name, a.len(), a.len() == 1 || a.len() == 2)?;
            let Some(j) = arg_json(&a[0])? else { return Ok(Value::Null) };
            let path = match a.get(1) {
                None => Vec::new(),
                Some(Value::Null) => return Ok(Value::Null),
                Some(p) => parse_path(&to_text(p).unwrap_or_default())?,
            };
            match lookup(&j, &path) {
                None => Value::Null,
                Some(J::Arr(x)) => Value::Integer(x.len() as i64),
                Some(_) => Value::Integer(0),
            }
        }
        "json_quote" => {
            arity(name, a.len(), a.len() == 1)?;
            Value::Text(text(&from_sql(&a[0])?))
        }
        "json_set" | "json_insert" | "json_replace" | "json_remove" => {
            let how = match name {
                "json_set" => Edit::Set,
                "json_insert" => Edit::Insert,
                "json_replace" => Edit::Replace,
                _ => Edit::Remove,
            };
            if how != Edit::Remove && a.len().is_multiple_of(2) {
                return Err(sql_err(format!("{name}() needs an odd number of arguments")));
            }
            let Some(mut j) = arg_json(&a[0])? else { return Ok(Value::Null) };
            let step = if how == Edit::Remove { 1 } else { 2 };
            for pv in a[1..].chunks(step) {
                if matches!(pv[0], Value::Null) {
                    return Ok(Value::Null);
                }
                let path = parse_path(&to_text(&pv[0]).unwrap_or_default())?;
                let v = if how == Edit::Remove { None } else { Some(from_sql(&pv[1])?) };
                if !edit(&mut j, &path, v.as_ref(), how) {
                    return Ok(Value::Null);
                }
            }
            Value::Text(text(&j))
        }
        "json_patch" => {
            arity(name, a.len(), a.len() == 2)?;
            let (Some(t), Some(p)) = (arg_json(&a[0])?, arg_json(&a[1])?) else { return Ok(Value::Null) };
            Value::Text(text(&patch(t, &p)))
        }
        _ => return Err(sql_err(format!("no such function: {name}"))),
    })
}

/// json_each's and json_tree's columns (the last two hidden, as in SQLite).
pub(crate) const EACH_COLUMNS: [&str; 10] = ["key", "value", "type", "atom", "id", "parent", "fullkey", "path", "json", "root"];

/// A path step as SQLite writes it in fullkey: `.key` when the key is a plain name, else
/// `."key"`; `[N]` for an array element.
fn key_step(raw: &str) -> String {
    let k = unescape(raw);
    let plain = k.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain { format!(".{k}") } else { format!(".\"{k}\"") }
}

/// json_each(X [, path]) and json_tree(X [, path]) (json1.html): a row for each element of the
/// array or object at the path (json_each), or for it and everything under it (json_tree).
/// `id` numbers the rows; SQLite's are offsets into its binary form, so they differ.
pub(crate) fn each(x: &Value, path: Option<&Value>, tree: bool) -> Result<Vec<Vec<Value>>> {
    let Some(j) = arg_json(x)? else { return Ok(Vec::new()) };
    let root = match path {
        None => "$".to_string(),
        Some(Value::Null) => return Ok(Vec::new()),
        Some(p) => to_text(p).unwrap_or_default(),
    };
    let steps = parse_path(&root)?;
    let Some(start) = lookup(&j, &steps) else { return Ok(Vec::new()) };
    let json_text = Value::Text(text(&j));
    let mut out = Vec::new();
    let mut id = 0i64;
    let row = |key: Value, v: &J, id: i64, parent: Option<i64>, fullkey: &str, path: &str| -> Vec<Value> {
        let atom = match v {
            J::Arr(_) | J::Obj(_) => Value::Null,
            v => to_sql(v),
        };
        vec![key, to_sql(v), Value::Text(type_name(v).into()), atom, Value::Integer(id), parent.map_or(Value::Null, Value::Integer), Value::Text(fullkey.into()), Value::Text(path.into()), json_text.clone(), Value::Text(root.clone())]
    };
    // The key of the value the path names: its last step.
    let start_key = match steps.last() {
        Some(Step::Key(k)) => Value::Text(k.clone()),
        Some(Step::Index(n, false)) => Value::Integer(*n as i64),
        _ => Value::Null,
    };
    if !tree {
        match start {
            J::Arr(a) => {
                for (i, v) in a.iter().enumerate() {
                    id += 1;
                    out.push(row(Value::Integer(i as i64), v, id, None, &format!("{root}[{i}]"), &root));
                }
            }
            J::Obj(o) => {
                for (k, v) in o {
                    id += 1;
                    out.push(row(Value::Text(unescape(k)), v, id, None, &format!("{root}{}", key_step(k)), &root));
                }
            }
            v => out.push(row(start_key, v, 0, None, &root, &root)),
        }
        return Ok(out);
    }
    // json_tree: the value at the path, then each child depth first.
    let parent_path = {
        let cut = root.rfind(['.', '[']).filter(|&i| i > 0).unwrap_or(1);
        if steps.is_empty() { "$".to_string() } else { root[..cut].to_string() }
    };
    type RowOf<'r> = dyn Fn(Value, &J, i64, Option<i64>, &str, &str) -> Vec<Value> + 'r;
    #[allow(clippy::too_many_arguments)]
    fn walk(v: &J, key: Value, parent: Option<i64>, fullkey: String, path: String, id: &mut i64, out: &mut Vec<Vec<Value>>, row: &RowOf<'_>) {
        *id += 1;
        let me = *id;
        out.push(row(key, v, me, parent, &fullkey, &path));
        match v {
            J::Arr(a) => {
                for (i, c) in a.iter().enumerate() {
                    walk(c, Value::Integer(i as i64), Some(me), format!("{fullkey}[{i}]"), fullkey.clone(), id, out, row);
                }
            }
            J::Obj(o) => {
                for (k, c) in o {
                    walk(c, Value::Text(unescape(k)), Some(me), format!("{fullkey}{}", key_step(k)), fullkey.clone(), id, out, row);
                }
            }
            _ => {}
        }
    }
    walk(start, start_key, None, root.clone(), parent_path, &mut id, &mut out, &row);
    Ok(out)
}

/// json_group_array / json_group_object's state: the members made so far.
#[derive(Clone, Debug, Default)]
pub(crate) struct Group {
    items: Vec<String>,
}

impl Group {
    pub(crate) fn step(&mut self, object: bool, args: &[Value]) -> Result<()> {
        if object {
            if matches!(args[0], Value::Null) {
                return Err(sql_err("json_object() labels must be TEXT"));
            }
            let mut s = String::new();
            quote_str(&to_text(&args[0]).unwrap_or_default(), &mut s);
            s.push(':');
            write(&from_sql(&args[1])?, &mut s);
            self.items.push(s);
        } else {
            self.items.push(text(&from_sql(&args[0])?));
        }
        Ok(())
    }

    pub(crate) fn finish(&self, object: bool) -> Value {
        let (o, c) = if object { ('{', '}') } else { ('[', ']') };
        Value::Text(format!("{o}{}{c}", self.items.join(",")))
    }
}
