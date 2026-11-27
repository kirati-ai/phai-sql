//! Built-in functions: the core ones, LIKE and GLOB, and the aggregates
//! (sqlite.org/lang_corefunc.html, lang_aggfunc.html).

use std::cmp::Ordering;

use super::convert::{compare, numeric, real_to_text, to_int, to_real, to_text, Coll};
use crate::error::{Error, Result};
use crate::value::Value;

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

fn arity(name: &str, args: &[Value], ok: impl Fn(usize) -> bool) -> Result<()> {
    if ok(args.len()) {
        Ok(())
    } else {
        Err(sql_err(format!("wrong number of arguments to function {name}()")))
    }
}

/// Whether `name` is an aggregate function (with this many arguments).
pub fn is_aggregate(name: &str, nargs: usize, star: bool) -> bool {
    match name {
        "count" => star || nargs <= 1,
        "sum" | "total" | "avg" => nargs == 1,
        "min" | "max" => nargs == 1,
        "group_concat" | "string_agg" => nargs == 1 || nargs == 2,
        _ => false,
    }
}

/// Whether a scalar function of this name exists (so unknown names fail when the statement is
/// prepared, as in SQLite).
pub fn exists(name: &str) -> bool {
    matches!(
        name,
        "abs" | "char" | "coalesce" | "concat" | "concat_ws" | "glob" | "hex" | "ifnull" | "iif" | "if" | "instr" | "length" | "char_length" | "character_length" | "octet_length" | "like" | "likely" | "unlikely" | "likelihood"
            | "lower" | "ltrim" | "max" | "min" | "nullif" | "quote" | "random" | "randomblob" | "replace" | "round" | "rtrim" | "sign" | "substr" | "substring" | "trim" | "typeof" | "unhex" | "unicode"
            | "upper" | "zeroblob" | "date" | "time" | "datetime" | "julianday" | "unixepoch" | "strftime" | "now" | "curdate" | "curtime" | "lcase" | "ucase" | "mid" | "left" | "right" | "printf" | "format"
    )
}

fn text_of(v: &Value) -> String {
    to_text(v).unwrap_or_default()
}

fn substr(args: &[Value]) -> Value {
    if args.iter().any(|a| matches!(a, Value::Null)) {
        return Value::Null;
    }
    let mut p1 = to_int(&args[1]).unwrap_or(0);
    let (mut p2, neg) = match args.get(2) {
        Some(z) => {
            let z = to_int(z).unwrap_or(0);
            if z < 0 {
                (z.saturating_neg(), true)
            } else {
                (z, false)
            }
        }
        None => (i64::MAX / 4, false),
    };
    let blob = matches!(args[0], Value::Blob(_));
    let chars: Vec<char>;
    let bytes: Vec<u8>;
    let len = if blob {
        bytes = match &args[0] {
            Value::Blob(b) => b.clone(),
            _ => unreachable!(),
        };
        chars = Vec::new();
        bytes.len() as i64
    } else {
        chars = text_of(&args[0]).chars().collect();
        bytes = Vec::new();
        chars.len() as i64
    };
    if p1 < 0 {
        p1 += len;
        if p1 < 0 {
            p2 += p1;
            if p2 < 0 {
                p2 = 0;
            }
            p1 = 0;
        }
    } else if p1 > 0 {
        p1 -= 1;
    } else if p2 > 0 {
        p2 -= 1;
    }
    if neg {
        p1 -= p2;
        if p1 < 0 {
            p2 += p1;
            p1 = 0;
        }
    }
    let start = p1.clamp(0, len) as usize;
    let end = (p1.saturating_add(p2.max(0))).clamp(0, len) as usize;
    if blob && bytes.is_empty() {
        // SQLite: an empty blob has no bytes to point at, and substr() of it is NULL.
        Value::Null
    } else if blob {
        Value::Blob(bytes[start..end.max(start)].to_vec())
    } else {
        Value::Text(chars[start..end.max(start)].iter().collect())
    }
}

fn trim(args: &[Value], left: bool, right: bool) -> Value {
    if args.iter().any(|a| matches!(a, Value::Null)) {
        return Value::Null;
    }
    let s = text_of(&args[0]);
    let set: Vec<char> = match args.get(1) {
        Some(v) => text_of(v).chars().collect(),
        None => vec![' '],
    };
    let mut t: &str = &s;
    if left {
        t = t.trim_start_matches(|c| set.contains(&c));
    }
    if right {
        t = t.trim_end_matches(|c| set.contains(&c));
    }
    Value::Text(t.to_string())
}

fn round(args: &[Value]) -> Value {
    let Some(x) = to_real(&args[0]) else { return Value::Null };
    let n = match args.get(1) {
        Some(Value::Null) => return Value::Null,
        Some(v) => to_int(v).unwrap_or(0).clamp(0, 30),
        None => 0,
    };
    if x.abs() >= 4503599627370496.0 {
        return Value::Real(x);
    }
    if n == 0 {
        let r = (x.abs() + 0.5).floor();
        return Value::Real(if x < 0.0 { -r } else { r });
    }
    Value::Real(fixed(x, n as usize).parse().unwrap_or(x))
}

/// `x` with `n` decimals as SQLite's printf %f writes it: the double's exact decimal digits,
/// rounded half away from zero at the last place (9.25 to one place is 9.3; 1.005, which is
/// really 1.00499999..., to two is 1.00).
fn fixed(x: f64, n: usize) -> String {
    let neg = x < 0.0;
    let exact = format!("{:.*}", n + 40, x.abs());
    let dot = exact.find('.').expect("a decimal point");
    let mut digits: Vec<u8> = exact.bytes().filter(u8::is_ascii_digit).collect();
    let int_len = dot;
    let keep = int_len + n;
    let up = digits.get(keep).is_some_and(|&d| d >= b'5');
    digits.truncate(keep);
    if up {
        let mut i = keep;
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let int_len = digits.len() - n;
    let mut body = String::from_utf8(digits[..int_len].to_vec()).expect("digits");
    if n > 0 {
        body.push('.');
        body.push_str(std::str::from_utf8(&digits[int_len..]).expect("digits"));
    }
    if neg && body.bytes().any(|c| c.is_ascii_digit() && c != b'0') {
        format!("-{body}")
    } else {
        body
    }
}

fn quote(v: &Value) -> Value {
    Value::Text(match v {
        Value::Null => "NULL".into(),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) => real_to_text(*r),
        Value::Text(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Blob(b) => format!("X'{}'", b.iter().map(|x| format!("{x:02X}")).collect::<String>()),
    })
}

fn eq_ci(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

/// `x LIKE pat`: `%` any run, `_` one character, ASCII letters without case.
pub fn like(pat: &str, s: &str, esc: Option<char>) -> bool {
    // The usual shapes - 'abc', 'abc%', '%abc', '%abc%' - without building anything. Comparing
    // bytes with ASCII case folded is right for UTF-8: other bytes compare exactly.
    if esc.is_none() && !pat.contains('_') {
        let (p, s) = (pat.as_bytes(), s.as_bytes());
        let inner = pat.trim_matches('%').as_bytes();
        if !inner.contains(&b'%') {
            let lead = p.first() == Some(&b'%');
            // A '%' at the end that isn't the same one as at the start.
            let trail = p.last() == Some(&b'%') && p.len() > usize::from(lead);
            match (lead, trail) {
                (false, false) => return eq_ci(p, s),
                (false, true) => return s.len() >= inner.len() && eq_ci(&s[..inner.len()], inner),
                (true, false) => return s.len() >= inner.len() && eq_ci(&s[s.len() - inner.len()..], inner),
                (true, true) => return inner.is_empty() || s.windows(inner.len()).any(|w| eq_ci(w, inner)),
            }
        }
    }
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = s.chars().collect();
    fn eq(a: char, b: char) -> bool {
        a == b || (a.is_ascii() && b.is_ascii() && a.eq_ignore_ascii_case(&b))
    }
    fn go(p: &[char], t: &[char], esc: Option<char>) -> bool {
        let (mut pi, mut ti) = (0, 0);
        let (mut star_p, mut star_t) = (usize::MAX, 0);
        while ti < t.len() {
            if pi < p.len() && Some(p[pi]) == esc && pi + 1 < p.len() {
                if eq(p[pi + 1], t[ti]) {
                    pi += 2;
                    ti += 1;
                    continue;
                }
            } else if pi < p.len() && p[pi] == '%' {
                star_p = pi;
                star_t = ti;
                pi += 1;
                continue;
            } else if pi < p.len() && (p[pi] == '_' || eq(p[pi], t[ti])) {
                pi += 1;
                ti += 1;
                continue;
            }
            if star_p != usize::MAX {
                pi = star_p + 1;
                star_t += 1;
                ti = star_t;
                continue;
            }
            return false;
        }
        while pi < p.len() && p[pi] == '%' {
            pi += 1;
        }
        pi == p.len()
    }
    go(&p, &t, esc)
}

/// `x GLOB pat`: `*`, `?` and `[...]`, with case.
pub fn glob(pat: &str, s: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = s.chars().collect();
    fn class(p: &[char], mut i: usize, c: char) -> Option<(bool, usize)> {
        // p[i] is just after '['.
        let negate = p.get(i) == Some(&'^');
        if negate {
            i += 1;
        }
        let mut matched = false;
        let mut first = true;
        while i < p.len() && (p[i] != ']' || first) {
            if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
                if p[i] <= c && c <= p[i + 2] {
                    matched = true;
                }
                i += 3;
            } else {
                if p[i] == c {
                    matched = true;
                }
                i += 1;
            }
            first = false;
        }
        if i >= p.len() {
            return None;
        }
        Some((matched != negate, i + 1))
    }
    fn go(p: &[char], t: &[char]) -> bool {
        if p.is_empty() {
            return t.is_empty();
        }
        match p[0] {
            '*' => (0..=t.len()).any(|k| go(&p[1..], &t[k..])),
            '?' => !t.is_empty() && go(&p[1..], &t[1..]),
            '[' => {
                let Some(&c) = t.first() else { return false };
                match class(p, 1, c) {
                    Some((true, next)) => go(&p[next..], &t[1..]),
                    _ => false,
                }
            }
            c => t.first() == Some(&c) && go(&p[1..], &t[1..]),
        }
    }
    go(&p, &t)
}

/// A scalar function's value.
pub fn call(name: &str, args: &[Value]) -> Result<Value> {
    let a = args;
    let null_in = || a.iter().any(|v| matches!(v, Value::Null));
    Ok(match name {
        "abs" => {
            arity(name, a, |n| n == 1)?;
            match &a[0] {
                Value::Null => Value::Null,
                Value::Integer(i) => Value::Integer(i.checked_abs().ok_or_else(|| sql_err("integer overflow"))?),
                v => Value::Real(to_real(v).unwrap_or(0.0).abs()),
            }
        }
        "coalesce" | "ifnull" => {
            arity(name, a, |n| if name == "ifnull" { n == 2 } else { n >= 2 })?;
            a.iter().find(|v| !matches!(v, Value::Null)).cloned().unwrap_or(Value::Null)
        }
        "nullif" => {
            arity(name, a, |n| n == 2)?;
            if compare(&a[0], &a[1], Coll::Binary) == Ordering::Equal {
                Value::Null
            } else {
                a[0].clone()
            }
        }
        "iif" | "if" => {
            arity(name, a, |n| n == 3)?;
            if super::convert::truth(&a[0]) == Some(true) {
                a[1].clone()
            } else {
                a[2].clone()
            }
        }
        "length" | "char_length" | "character_length" => {
            arity(name, a, |n| n == 1)?;
            match &a[0] {
                Value::Null => Value::Null,
                Value::Blob(b) => Value::Integer(b.len() as i64),
                Value::Text(s) => Value::Integer(s.split('\0').next().unwrap_or("").chars().count() as i64),
                v => Value::Integer(text_of(v).chars().count() as i64),
            }
        }
        "octet_length" => {
            arity(name, a, |n| n == 1)?;
            match &a[0] {
                Value::Null => Value::Null,
                Value::Blob(b) => Value::Integer(b.len() as i64),
                v => Value::Integer(text_of(v).len() as i64),
            }
        }
        "lower" | "upper" | "lcase" | "ucase" => {
            arity(name, a, |n| n == 1)?;
            match &a[0] {
                Value::Null => Value::Null,
                v => {
                    let s = text_of(v);
                    Value::Text(if name == "lower" || name == "lcase" { s.to_ascii_lowercase() } else { s.to_ascii_uppercase() })
                }
            }
        }
        "substr" | "substring" | "mid" => {
            arity(name, a, |n| n == 2 || n == 3)?;
            substr(a)
        }
        "left" | "right" => {
            arity(name, a, |n| n == 2)?;
            if null_in() {
                return Ok(Value::Null);
            }
            let s: Vec<char> = text_of(&a[0]).chars().collect();
            let n = to_int(&a[1]).unwrap_or(0).clamp(0, s.len() as i64) as usize;
            Value::Text(if name == "left" { s[..n].iter().collect() } else { s[s.len() - n..].iter().collect() })
        }
        "trim" => {
            arity(name, a, |n| n == 1 || n == 2)?;
            trim(a, true, true)
        }
        "ltrim" => {
            arity(name, a, |n| n == 1 || n == 2)?;
            trim(a, true, false)
        }
        "rtrim" => {
            arity(name, a, |n| n == 1 || n == 2)?;
            trim(a, false, true)
        }
        "replace" => {
            arity(name, a, |n| n == 3)?;
            if null_in() {
                return Ok(Value::Null);
            }
            let (s, from, to) = (text_of(&a[0]), text_of(&a[1]), text_of(&a[2]));
            Value::Text(if from.is_empty() { s } else { s.replace(&from, &to) })
        }
        "instr" => {
            arity(name, a, |n| n == 2)?;
            if null_in() {
                return Ok(Value::Null);
            }
            match (&a[0], &a[1]) {
                (Value::Blob(h), Value::Blob(n)) => Value::Integer(if n.is_empty() { 1 } else { h.windows(n.len()).position(|w| w == n.as_slice()).map_or(0, |p| p as i64 + 1) }),
                _ => {
                    let (h, n) = (text_of(&a[0]), text_of(&a[1]));
                    Value::Integer(h.find(&n).map_or(0, |byte| h[..byte].chars().count() as i64 + 1))
                }
            }
        }
        "hex" => {
            arity(name, a, |n| n == 1)?;
            let bytes = match &a[0] {
                Value::Null => Vec::new(),
                Value::Blob(b) => b.clone(),
                v => text_of(v).into_bytes(),
            };
            Value::Text(bytes.iter().map(|b| format!("{b:02X}")).collect())
        }
        "unhex" => {
            arity(name, a, |n| n == 1 || n == 2)?;
            if null_in() {
                return Ok(Value::Null);
            }
            let ignore: Vec<char> = a.get(1).map(|v| text_of(v).chars().collect()).unwrap_or_default();
            let digits: String = text_of(&a[0]).chars().filter(|c| !ignore.contains(c)).collect();
            if digits.len() % 2 != 0 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
                return Ok(Value::Null);
            }
            Value::Blob((0..digits.len()).step_by(2).map(|k| u8::from_str_radix(&digits[k..k + 2], 16).expect("hex")).collect())
        }
        "quote" => {
            arity(name, a, |n| n == 1)?;
            quote(&a[0])
        }
        "typeof" => {
            arity(name, a, |n| n == 1)?;
            Value::Text(
                match a[0] {
                    Value::Null => "null",
                    Value::Integer(_) => "integer",
                    Value::Real(_) => "real",
                    Value::Text(_) => "text",
                    Value::Blob(_) => "blob",
                }
                .into(),
            )
        }
        "round" => {
            arity(name, a, |n| n == 1 || n == 2)?;
            round(a)
        }
        "sign" => {
            arity(name, a, |n| n == 1)?;
            match &a[0] {
                Value::Integer(i) => Value::Integer(i.signum()),
                Value::Real(r) => Value::Integer(if *r > 0.0 { 1 } else if *r < 0.0 { -1 } else { 0 }),
                Value::Text(s) => match super::convert::text_as_number(s) {
                    Some(Value::Integer(i)) => Value::Integer(i.signum()),
                    Some(Value::Real(r)) => Value::Integer(if r > 0.0 { 1 } else if r < 0.0 { -1 } else { 0 }),
                    _ => Value::Null,
                },
                _ => Value::Null,
            }
        }
        "max" | "min" => {
            arity(name, a, |n| n >= 2)?;
            if null_in() {
                return Ok(Value::Null);
            }
            let mut best = &a[0];
            for v in &a[1..] {
                let o = compare(v, best, Coll::Binary);
                if (name == "max" && o == Ordering::Greater) || (name == "min" && o == Ordering::Less) {
                    best = v;
                }
            }
            best.clone()
        }
        "char" => Value::Text(a.iter().filter_map(|v| to_int(v).and_then(|c| char::from_u32(c as u32))).collect()),
        "unicode" => {
            arity(name, a, |n| n == 1)?;
            match &a[0] {
                Value::Null => Value::Null,
                v => text_of(v).chars().next().filter(|&c| c != ' ').map_or(Value::Null, |c| Value::Integer(c as i64)),
            }
        }
        "zeroblob" => {
            arity(name, a, |n| n == 1)?;
            Value::Blob(vec![0; to_int(&a[0]).unwrap_or(0).clamp(0, 1 << 30) as usize])
        }
        "concat" => {
            arity(name, a, |n| n >= 1)?;
            Value::Text(a.iter().filter_map(to_text).collect())
        }
        "concat_ws" => {
            arity(name, a, |n| n >= 2)?;
            match to_text(&a[0]) {
                None => Value::Null,
                Some(sep) => Value::Text(a[1..].iter().filter_map(to_text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(&sep)),
            }
        }
        "like" => {
            arity(name, a, |n| n == 2 || n == 3)?;
            if null_in() {
                return Ok(Value::Null);
            }
            let esc = a.get(2).map(text_of).and_then(|e| e.chars().next());
            Value::Integer(like(&text_of(&a[0]), &text_of(&a[1]), esc) as i64)
        }
        "glob" => {
            arity(name, a, |n| n == 2)?;
            if null_in() {
                return Ok(Value::Null);
            }
            Value::Integer(glob(&text_of(&a[0]), &text_of(&a[1])) as i64)
        }
        "likely" | "unlikely" => {
            arity(name, a, |n| n == 1)?;
            a[0].clone()
        }
        "likelihood" => {
            arity(name, a, |n| n == 2)?;
            a[0].clone()
        }
        "random" => {
            arity(name, a, |n| n == 0)?;
            Value::Integer(random_u64() as i64)
        }
        "randomblob" => {
            arity(name, a, |n| n == 1)?;
            let n = to_int(&a[0]).unwrap_or(1).clamp(1, 1 << 20) as usize;
            Value::Blob((0..n).map(|_| random_u64() as u8).collect())
        }
        "printf" | "format" => {
            arity(name, a, |n| n >= 1)?;
            match &a[0] {
                Value::Null => Value::Null,
                f => Value::Text(printf(&text_of(f), &a[1..])),
            }
        }
        "date" | "time" | "datetime" | "julianday" | "unixepoch" | "strftime" | "now" | "curdate" | "curtime" => super::datetime::call(name, a)?,
        _ => return Err(sql_err(format!("no such function: {name}"))),
    })
}

/// Kahan-Babuska-Neumaier summation, as SQLite's sum(), total() and avg() use.
fn kbn(s: &mut f64, c: &mut f64, r: f64) {
    let t = *s + r;
    if s.abs() > r.abs() {
        *c += (*s - t) + r;
    } else {
        *c += (r - t) + *s;
    }
    *s = t;
}

fn random_u64() -> u64 {
    use std::cell::Cell;
    thread_local!(static STATE: Cell<u64> = Cell::new({
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        t | 1
    }));
    STATE.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        x
    })
}

/// printf/format: %d %i %u %f %e %g %s %q %Q %x %X %c %%, with width, precision and the `-`, `0`,
/// `+` and space flags.
fn printf(f: &str, args: &[Value]) -> String {
    let mut out = String::new();
    let mut it = f.chars().peekable();
    let mut next = 0;
    let mut arg = || {
        let v = args.get(next).cloned().unwrap_or(Value::Null);
        next += 1;
        v
    };
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let (mut left, mut zero, mut plus, mut space) = (false, false, false, false);
        while let Some(&fl) = it.peek() {
            match fl {
                '-' => left = true,
                '0' => zero = true,
                '+' => plus = true,
                ' ' => space = true,
                _ => break,
            }
            it.next();
        }
        let mut width = String::new();
        while let Some(&d) = it.peek().filter(|d| d.is_ascii_digit()) {
            width.push(d);
            it.next();
        }
        let mut prec: Option<usize> = None;
        if it.peek() == Some(&'.') {
            it.next();
            let mut p = String::new();
            while let Some(&d) = it.peek().filter(|d| d.is_ascii_digit()) {
                p.push(d);
                it.next();
            }
            prec = Some(p.parse().unwrap_or(0));
        }
        while matches!(it.peek(), Some('l')) {
            it.next();
        }
        let Some(conv) = it.next() else { break };
        let width: usize = width.parse().unwrap_or(0);
        let signed = |s: String, neg: bool| -> String {
            if neg {
                format!("-{s}")
            } else if plus {
                format!("+{s}")
            } else if space {
                format!(" {s}")
            } else {
                s
            }
        };
        let body = match conv {
            '%' => "%".to_string(),
            'd' | 'i' | 'u' => {
                let v = to_int(&arg()).unwrap_or(0);
                signed(v.unsigned_abs().to_string(), v < 0)
            }
            'f' => {
                let v = to_real(&arg()).unwrap_or(0.0);
                signed(fixed(v.abs(), prec.unwrap_or(6)), v < 0.0)
            }
            'e' | 'E' => {
                let v = to_real(&arg()).unwrap_or(0.0);
                let s = format!("{:.*e}", prec.unwrap_or(6), v.abs());
                let (m, e) = s.split_once('e').expect("exponent");
                let e: i32 = e.parse().expect("number");
                let s = format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
                signed(if conv == 'E' { s.to_uppercase() } else { s }, v < 0.0)
            }
            'g' | 'G' => {
                let v = to_real(&arg()).unwrap_or(0.0);
                signed(real_to_text(v.abs()).trim_end_matches(".0").to_string(), v < 0.0)
            }
            's' | 'z' => {
                let s = to_text(&arg()).unwrap_or_default();
                match prec {
                    Some(p) => s.chars().take(p).collect(),
                    None => s,
                }
            }
            'q' => to_text(&arg()).map(|s| s.replace('\'', "''")).unwrap_or_else(|| "(NULL)".into()),
            'Q' => match arg() {
                Value::Null => "NULL".into(),
                v => format!("'{}'", text_of(&v).replace('\'', "''")),
            },
            'x' => format!("{:x}", to_int(&arg()).unwrap_or(0)),
            'X' => format!("{:X}", to_int(&arg()).unwrap_or(0)),
            'o' => format!("{:o}", to_int(&arg()).unwrap_or(0)),
            'c' => text_of(&arg()).chars().next().map(String::from).unwrap_or_default(),
            other => format!("%{other}"),
        };
        // Widths count bytes, as in SQLite's printf.
        let n = body.len();
        if n >= width {
            out.push_str(&body);
        } else if left {
            out.push_str(&body);
            out.push_str(&" ".repeat(width - n));
        } else if zero && matches!(conv, 'd' | 'i' | 'u' | 'f' | 'e' | 'E' | 'g' | 'G') {
            let (sign, digits) = if body.starts_with(['-', '+', ' ']) { body.split_at(1) } else { ("", body.as_str()) };
            out.push_str(sign);
            out.push_str(&"0".repeat(width - n));
            out.push_str(digits);
        } else {
            out.push_str(&" ".repeat(width - n));
            out.push_str(&body);
        }
    }
    out
}

/// An aggregate's running state.
#[derive(Clone, Debug)]
pub enum AggState {
    Count(i64),
    Sum { int: i64, s: f64, c: f64, approx: bool, overflow: bool, any: bool },
    Total { s: f64, c: f64 },
    Avg { s: f64, c: f64, n: i64 },
    MinMax(Option<Value>),
    GroupConcat { out: Option<String> },
}

impl AggState {
    pub fn new(name: &str) -> AggState {
        match name {
            "count" => AggState::Count(0),
            "sum" => AggState::Sum { int: 0, s: 0.0, c: 0.0, approx: false, overflow: false, any: false },
            "total" => AggState::Total { s: 0.0, c: 0.0 },
            "avg" => AggState::Avg { s: 0.0, c: 0.0, n: 0 },
            "min" | "max" => AggState::MinMax(None),
            _ => AggState::GroupConcat { out: None },
        }
    }

    /// Adds one row. `args` is empty for count(*). Returns whether a min/max changed.
    pub fn step(&mut self, name: &str, args: &[Value], coll: Coll) -> bool {
        match self {
            AggState::Count(n) => {
                if args.is_empty() || !matches!(args[0], Value::Null) {
                    *n += 1;
                }
            }
            AggState::Sum { int, s, c, approx, overflow, any } => match numeric(&args[0]) {
                Value::Null => {}
                Value::Integer(i) => {
                    *any = true;
                    if *approx {
                        kbn(s, c, i as f64);
                    } else {
                        match int.checked_add(i) {
                            Some(x) => *int = x,
                            None => {
                                *overflow = true;
                                *approx = true;
                                *s = *int as f64;
                                *c = 0.0;
                                kbn(s, c, i as f64);
                            }
                        }
                    }
                }
                Value::Real(r) => {
                    *any = true;
                    if !*approx {
                        *approx = true;
                        *s = *int as f64;
                        *c = 0.0;
                    }
                    *overflow = false;
                    kbn(s, c, r);
                }
                _ => {}
            },
            AggState::Total { s, c } => {
                if let Some(r) = to_real(&args[0]).filter(|_| !matches!(args[0], Value::Null)) {
                    kbn(s, c, r);
                }
            }
            AggState::Avg { s, c, n } => {
                if !matches!(args[0], Value::Null) {
                    kbn(s, c, to_real(&args[0]).unwrap_or(0.0));
                    *n += 1;
                }
            }
            AggState::MinMax(best) => {
                if matches!(args[0], Value::Null) {
                    return false;
                }
                let better = match best {
                    None => true,
                    Some(b) => {
                        let o = compare(&args[0], b, coll);
                        if name == "max" {
                            o == Ordering::Greater
                        } else {
                            o == Ordering::Less
                        }
                    }
                };
                if better {
                    *best = Some(args[0].clone());
                }
                return better;
            }
            AggState::GroupConcat { out } => {
                if let Some(s) = to_text(&args[0]) {
                    match out {
                        None => *out = Some(s),
                        Some(o) => {
                            let sep = match args.get(1) {
                                Some(v) => to_text(v).unwrap_or_default(),
                                None => ",".into(),
                            };
                            o.push_str(&sep);
                            o.push_str(&s);
                        }
                    }
                }
            }
        }
        false
    }

    pub fn finish(&self) -> Result<Value> {
        Ok(match self {
            AggState::Count(n) => Value::Integer(*n),
            AggState::Sum { int, s, c, approx, overflow, any } => {
                if !any {
                    Value::Null
                } else if *overflow {
                    return Err(sql_err("integer overflow"));
                } else if *approx {
                    Value::Real(s + c)
                } else {
                    Value::Integer(*int)
                }
            }
            AggState::Total { s, c } => Value::Real(s + c),
            AggState::Avg { s, c, n } => {
                if *n == 0 {
                    Value::Null
                } else {
                    Value::Real((s + c) / *n as f64)
                }
            }
            AggState::MinMax(b) => b.clone().unwrap_or(Value::Null),
            AggState::GroupConcat { out } => out.clone().map_or(Value::Null, Value::Text),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_and_glob() {
        assert!(like("a%", "ABC", None));
        assert!(like("%ดา", "อันดา", None));
        assert!(like("_b_", "abc", None));
        assert!(!like("a_", "abc", None));
        assert!(like("10!%", "10%", Some('!')));
        assert!(glob("a*c", "abbbc"));
        assert!(!glob("A*", "abc"));
        assert!(glob("[a-c]?", "bz"));
        assert!(glob("[^0-9]*", "x1"));
    }

    #[test]
    fn substr_cases() {
        let s = |a: &[Value]| substr(a);
        let t = |x: &str| Value::Text(x.into());
        assert_eq!(s(&[t("อันดา"), Value::Integer(2), Value::Integer(2)]), t("\u{e31}น"));
        assert_eq!(s(&[t("hello"), Value::Integer(-3)]), t("llo"));
        assert_eq!(s(&[t("hello"), Value::Integer(0), Value::Integer(2)]), t("h"));
        assert_eq!(s(&[t("hello"), Value::Integer(3), Value::Integer(-2)]), t("he"));
    }
}
