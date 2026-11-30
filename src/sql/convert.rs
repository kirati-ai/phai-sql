//! Turning values into one another as SQLite does: text to numbers, numbers to text, affinities,
//! CAST, and the order of values with collations.

use std::cmp::Ordering;

use crate::schema::Affinity;
use crate::value::Value;

/// A collating sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coll {
    Binary,
    NoCase,
    RTrim,
    /// phai-sql's own: Thai in dictionary order (see `thai_key`). SQLite has no such collation, so
    /// it is for queries only; a table or index stored with it is refused (SQLite couldn't check
    /// or use the file then).
    Thai,
}

/// Thai's dictionary order, as a sort key in three levels:
/// 1. the letters, a leading vowel (เ แ โ ใ ไ) put after the consonant it is written before
///    (it is said after it), tone marks and the other marks above (็ ่ ้ ๊ ๋ ์ ๎) left out;
/// 2. those marks, in order, to break a tie (กา before ก่า before ก้า);
/// 3. the text's own bytes, so that different texts are never equal.
/// Characters that aren't Thai keep their place in Unicode's order.
fn thai_key(s: &str) -> (Vec<u32>, Vec<u32>) {
    let chars: Vec<char> = s.chars().collect();
    let mut primary = Vec::with_capacity(chars.len());
    let mut marks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if ('\u{0e40}'..='\u{0e44}').contains(&c) && chars.get(i + 1).is_some_and(|n| ('\u{0e01}'..='\u{0e2e}').contains(n)) {
            primary.push(chars[i + 1] as u32);
            primary.push(c as u32);
            i += 2;
            continue;
        }
        if ('\u{0e47}'..='\u{0e4c}').contains(&c) || c == '\u{0e4e}' {
            marks.push(c as u32);
        } else {
            primary.push(c as u32);
        }
        i += 1;
    }
    (primary, marks)
}

fn thai_compare(a: &str, b: &str) -> Ordering {
    let (pa, ma) = thai_key(a);
    let (pb, mb) = thai_key(b);
    pa.cmp(&pb).then_with(|| ma.cmp(&mb)).then_with(|| a.as_bytes().cmp(b.as_bytes()))
}

impl Coll {
    pub fn from_name(name: &str) -> Option<Coll> {
        match name.to_ascii_uppercase().as_str() {
            "BINARY" => Some(Coll::Binary),
            "NOCASE" => Some(Coll::NoCase),
            "RTRIM" => Some(Coll::RTrim),
            "THAI" => Some(Coll::Thai),
            _ => None,
        }
    }

    /// UTF-8 text compared as bytes: BINARY is byte order, NOCASE folds ASCII letters, RTRIM drops
    /// trailing spaces - all byte-wise, so no check of the UTF-8 is needed.
    pub fn compare_bytes(self, a: &[u8], b: &[u8]) -> Ordering {
        match self {
            Coll::Binary => a.cmp(b),
            Coll::NoCase => a.iter().map(u8::to_ascii_lowercase).cmp(b.iter().map(u8::to_ascii_lowercase)),
            Coll::RTrim => {
                let t = |s: &[u8]| s.len() - s.iter().rev().take_while(|&&c| c == b' ').count();
                a[..t(a)].cmp(&b[..t(b)])
            }
            Coll::Thai => thai_compare(&String::from_utf8_lossy(a), &String::from_utf8_lossy(b)),
        }
    }

    pub fn compare(self, a: &str, b: &str) -> Ordering {
        match self {
            Coll::Binary => a.as_bytes().cmp(b.as_bytes()),
            Coll::NoCase => {
                let la = a.bytes().map(|c| c.to_ascii_lowercase());
                let lb = b.bytes().map(|c| c.to_ascii_lowercase());
                la.cmp(lb)
            }
            Coll::RTrim => a.trim_end_matches(' ').as_bytes().cmp(b.trim_end_matches(' ').as_bytes()),
            Coll::Thai => thai_compare(a, b),
        }
    }
}

fn rank(v: &Value) -> u8 {
    match v {
        Value::Null => 0,
        Value::Integer(_) | Value::Real(_) => 1,
        Value::Text(_) => 2,
        Value::Blob(_) => 3,
    }
}

/// An integer against a real, exactly (not by turning the integer into a real).
pub fn int_real(i: i64, r: f64) -> Ordering {
    if r.is_nan() {
        return Ordering::Greater;
    }
    if r < -9_223_372_036_854_775_808.0 {
        return Ordering::Greater;
    }
    if r >= 9_223_372_036_854_775_808.0 {
        return Ordering::Less;
    }
    let t = r.trunc();
    let ti = t as i64;
    match i.cmp(&ti) {
        Ordering::Equal => 0.0f64.partial_cmp(&(r - t)).unwrap_or(Ordering::Equal),
        o => o,
    }
}

/// SQLite's order of any two values: NULL, numbers, text (by collation), blobs.
pub fn compare(a: &Value, b: &Value, coll: Coll) -> Ordering {
    match (a, b) {
        (Value::Integer(x), Value::Integer(y)) => x.cmp(y),
        (Value::Real(x), Value::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Integer(x), Value::Real(y)) => int_real(*x, *y),
        (Value::Real(x), Value::Integer(y)) => int_real(*y, *x).reverse(),
        (Value::Text(x), Value::Text(y)) => coll.compare(x, y),
        (Value::Blob(x), Value::Blob(y)) => x.cmp(y),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// The significant digits SQLite 3.54's `%!.17g` gives for a positive real, and the decimal
/// exponent of the first: as its sqlite3FpDecode makes them. 18 digits are worked out, then
/// rounded (half up) to 17, unless fewer give the same number back: when the 15th and 16th
/// digits are 9s, the digits before the run of 9s rounded up; when the 14th to 16th are 0s (or
/// the number is 1e17 or more), the digits before the run of 0s.
fn sqlite_digits(r: f64) -> (String, i32) {
    // 18 (or 19) digits as SQLite's own arithmetic gives them; `e`: the power of ten of the first.
    let (dec, last) = super::fpconv::decimal(r);
    let e = last + dec.len() as i32 - 1;
    let mant = dec;
    let mut z: Vec<u8> = mant.bytes().filter(u8::is_ascii_digit).collect();
    let n = z.len();
    let same = |digits: &[u8], v2: u64, jj: usize| -> bool {
        let _ = digits;
        // v2 * 10^(e + 1 - jj): back to a double, and the same one?
        format!("{v2}e{}", e + 1 - jj as i32).parse::<f64>().ok() == Some(r)
    };
    let num = |d: &[u8]| -> u64 { d.iter().fold(0u64, |a, &c| a * 10 + u64::from(c - b'0')) };
    let mut round = 17;
    if z[15] == b'9' && z[14] == b'9' {
        let mut jj = 14;
        while jj > 0 && z[jj - 1] == b'9' {
            jj -= 1;
        }
        let v2 = if jj == 0 { 1 } else { num(&z[..jj]) + 1 };
        if same(&z, v2, jj) {
            round = jj + 1;
        }
    } else if e + 1 >= n as i32 || (z[15] == b'0' && z[14] == b'0' && z[13] == b'0') {
        let mut jj = 13;
        while z[jj - 1] == b'0' {
            jj -= 1;
        }
        if same(&z, num(&z[..jj]), jj) {
            round = jj + 1;
        }
    }
    let mut exp = e;
    let mut out: Vec<u8> = z[..round].to_vec();
    if z[round] >= b'5' {
        let mut j = round;
        loop {
            if j == 0 {
                out.insert(0, b'1');
                exp += 1;
                break;
            }
            j -= 1;
            if out[j] == b'9' {
                out[j] = b'0';
            } else {
                out[j] += 1;
                break;
            }
        }
    }
    z.clear();
    while out.len() > 1 && out.last() == Some(&b'0') {
        out.pop();
    }
    (String::from_utf8(out).expect("digits"), exp)
}

/// How SQLite (3.54) writes a real as text (`%!.17g`): its digits from `sqlite_digits`, always
/// with a decimal point; the exponent form below 1e-4 and from 1e17, with exponents of at
/// least two digits.
pub fn real_to_text(r: f64) -> String {
    if r.is_infinite() {
        return if r > 0.0 { "Inf".into() } else { "-Inf".into() };
    }
    if r.is_nan() {
        return "NaN".into();
    }
    // -0.0 too: SQLite's sqlite3FpDecode gives a zero no sign (CAST(-0.0 AS TEXT) is '0.0').
    if r == 0.0 {
        return "0.0".into();
    }
    let neg = r < 0.0;
    let (digits, exp) = sqlite_digits(r.abs());
    let digits = digits.as_str();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if exp < -4 || exp >= 17 {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(if digits.len() > 1 { &digits[1..] } else { "0" });
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exp.abs()));
    } else if exp < 0 {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            out.push_str(digits);
            for _ in digits.len()..int_len {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    }
    out
}

/// A value as text, as `||` and CAST(... AS TEXT) give it.
pub fn to_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Integer(i) => Some(i.to_string()),
        Value::Real(r) => Some(real_to_text(*r)),
        Value::Text(s) => Some(s.clone()),
        Value::Blob(b) => Some(String::from_utf8_lossy(b).into_owned()),
    }
}

/// SQLite's spaces around numbers: space, tab, newline, vertical tab, form feed, return.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// The length of the longest prefix of `s` that is a number, and whether it is a whole,
/// well-formed number (only spaces around it).
fn number_prefix(s: &str) -> (usize, bool, bool) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_space(b[i]) {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut int_digits = i - digits_start;
    let mut real = false;
    if i < b.len() && b[i] == b'.' {
        let dot = i;
        i += 1;
        let frac_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if int_digits == 0 && i == frac_start {
            i = dot;
        } else {
            real = true;
            int_digits += i - frac_start;
        }
    }
    if int_digits == 0 {
        return (start.min(0), false, false);
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
            real = true;
        }
    }
    let end = i;
    let mut k = i;
    while k < b.len() && is_space(b[k]) {
        k += 1;
    }
    (end, k == b.len(), real)
}

fn parse_num(s: &str, real: bool) -> Value {
    let t = s.trim();
    if !real {
        if let Ok(i) = t.parse::<i64>() {
            return Value::Integer(i);
        }
    }
    Value::Real(t.parse::<f64>().unwrap_or(0.0))
}

/// Text as a number if all of it is one (spaces around allowed): numeric affinity.
pub fn text_as_number(s: &str) -> Option<Value> {
    let (end, whole, real) = number_prefix(s);
    if end == 0 || !whole {
        return None;
    }
    Some(parse_num(&s[..end], real))
}

/// The number at the start of text, 0 if none: what arithmetic does with text.
pub fn text_prefix_number(s: &str) -> Value {
    let (end, _, real) = number_prefix(s);
    if end == 0 {
        return Value::Integer(0);
    }
    parse_num(&s[..end], real)
}

/// A value for arithmetic: NULL stays NULL, text and blobs give their leading number.
pub fn numeric(v: &Value) -> Value {
    match v {
        Value::Text(s) => text_prefix_number(s),
        Value::Blob(b) => text_prefix_number(&String::from_utf8_lossy(b)),
        v => v.clone(),
    }
}

/// A real as an integer, truncated and clamped.
pub fn real_to_int(r: f64) -> i64 {
    if r.is_nan() {
        0
    } else if r <= -9.223_372_036_854_775_808e18 {
        i64::MIN
    } else if r >= 9.223_372_036_854_775_807e18 {
        i64::MAX
    } else {
        r as i64
    }
}

/// The integer at the start of text: digits only, clamped when too big (SQLite's Atoi64), so
/// '1e3' is 1 and '12.9' is 12.
pub fn text_int_prefix(s: &str) -> i64 {
    let b = s.as_bytes();
    let b = &b[b.iter().take_while(|&&c| is_space(c)).count()..];
    let (neg, digits) = match b.first() {
        Some(b'-') => (true, &b[1..]),
        Some(b'+') => (false, &b[1..]),
        _ => (false, b),
    };
    let mut v: i128 = 0;
    for &d in digits.iter().take_while(|d| d.is_ascii_digit()) {
        v = (v * 10 + i128::from(d - b'0')).min(i128::from(i64::MAX) + 1);
    }
    let v = if neg { -v } else { v };
    v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// A value as an integer, as SQLite's sqlite3_value_int64 gives it.
pub fn to_int(v: &Value) -> Option<i64> {
    match v {
        Value::Null => None,
        Value::Integer(i) => Some(*i),
        Value::Real(r) => Some(real_to_int(*r)),
        Value::Text(s) => Some(text_int_prefix(s)),
        Value::Blob(b) => Some(text_int_prefix(&String::from_utf8_lossy(b))),
    }
}

pub fn to_real(v: &Value) -> Option<f64> {
    match numeric(v) {
        Value::Integer(i) => Some(i as f64),
        Value::Real(r) => Some(r),
        _ => None,
    }
}

/// Truth as WHERE sees it: NULL is unknown, numbers are true when not zero, text by its number.
pub fn truth(v: &Value) -> Option<bool> {
    match v {
        Value::Null => None,
        Value::Integer(i) => Some(*i != 0),
        Value::Real(r) => Some(*r != 0.0),
        v => Some(to_real(v).is_some_and(|r| r != 0.0)),
    }
}

/// sqlite3RealSameAsInt: `r` is the integer it truncates to, within +/-2^51 (or zero).
fn real_same_as_int(r: f64) -> bool {
    let i = real_to_int(r);
    r == 0.0 || ((i as f64).to_bits() == r.to_bits() && (-2_251_799_813_685_248..2_251_799_813_685_248).contains(&i))
}

/// A real that is a whole number within range, as an integer (NUMERIC and INTEGER affinity).
fn intify(r: f64) -> Value {
    if r.fract() == 0.0 && r > -9.223_372_036_854_775e18 && r < 9.223_372_036_854_775e18 {
        Value::Integer(r as i64)
    } else {
        Value::Real(r)
    }
}

/// An affinity applied to a value, as when it is compared with a column or stored in one.
pub fn apply_affinity(v: Value, a: Affinity) -> Value {
    match a {
        Affinity::Blob => v,
        Affinity::Text => match v {
            Value::Integer(_) | Value::Real(_) => Value::Text(to_text(&v).expect("a number")),
            v => v,
        },
        Affinity::Integer | Affinity::Numeric => match v {
            Value::Text(ref s) => match text_as_number(s) {
                Some(Value::Real(r)) => intify(r),
                Some(n) => n,
                None => v,
            },
            Value::Real(r) => intify(r),
            v => v,
        },
        Affinity::Real => match v {
            Value::Text(ref s) => match text_as_number(s) {
                Some(Value::Integer(i)) => Value::Real(i as f64),
                Some(n) => n,
                None => v,
            },
            Value::Integer(i) => Value::Real(i as f64),
            v => v,
        },
    }
}

/// CAST(v AS type).
pub fn cast(v: &Value, type_name: &str) -> Value {
    if matches!(v, Value::Null) {
        return Value::Null;
    }
    match crate::schema::affinity_of(type_name) {
        Affinity::Text => Value::Text(to_text(v).expect("not null")),
        Affinity::Blob => match v {
            Value::Blob(b) => Value::Blob(b.clone()),
            v => Value::Blob(to_text(v).expect("not null").into_bytes()),
        },
        Affinity::Integer => match v {
            Value::Real(r) => Value::Integer(real_to_int(*r)),
            v => Value::Integer(to_int(v).unwrap_or(0)),
        },
        Affinity::Real => match numeric(v) {
            Value::Integer(i) => Value::Real(i as f64),
            n => n,
        },
        Affinity::Numeric => match v {
            Value::Integer(_) | Value::Real(_) => v.clone(),
            // sqlite3VdbeMemNumerify: a real becomes an integer only when it is one within
            // +/-2^51 (sqlite3RealSameAsInt): CAST('1e18' AS NUMERIC) stays a real.
            _ => match numeric(v) {
                Value::Real(r) if real_same_as_int(r) => Value::Integer(r as i64),
                n => n,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reals_as_sqlite_writes_them() {
        assert_eq!(real_to_text(1.0), "1.0");
        // As SQLite 3.54 writes them (17 digits when 15 don't give the number back).
        assert_eq!(real_to_text(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(real_to_text(0.1), "0.1");
        assert_eq!(real_to_text(1.0 / 3.0), "0.33333333333333332");
        assert_eq!(real_to_text(49.47), "49.47");
        assert_eq!(real_to_text(-2.5), "-2.5");
        assert_eq!(real_to_text(1e20), "1.0e+20");
        assert_eq!(real_to_text(1.5e-7), "1.5e-07");
        assert_eq!(real_to_text(123456789012345.0), "123456789012345.0");
        assert_eq!(real_to_text(1234567890123456.0), "1234567890123456.0");
        assert_eq!(real_to_text(1e17), "1.0e+17");
        assert_eq!(real_to_text(0.0001), "0.0001");
        assert_eq!(real_to_text(100.0), "100.0");
    }

    #[test]
    fn numbers_in_text() {
        assert_eq!(text_as_number(" 12 "), Some(Value::Integer(12)));
        assert_eq!(text_as_number("1e3"), Some(Value::Real(1000.0)));
        assert_eq!(text_as_number(".5"), Some(Value::Real(0.5)));
        assert_eq!(text_as_number("12abc"), None);
        assert_eq!(text_as_number("inf"), None);
        assert_eq!(text_prefix_number("12abc"), Value::Integer(12));
        assert_eq!(text_prefix_number("1.5x"), Value::Real(1.5));
        assert_eq!(text_prefix_number("abc"), Value::Integer(0));
        assert_eq!(text_prefix_number("-"), Value::Integer(0));
    }

    #[test]
    fn order_of_values() {
        assert_eq!(compare(&Value::Integer(1), &Value::Real(1.5), Coll::Binary), Ordering::Less);
        assert_eq!(compare(&Value::Integer(2), &Value::Real(2.0), Coll::Binary), Ordering::Equal);
        assert_eq!(compare(&Value::Real(9e18), &Value::Integer(i64::MAX), Coll::Binary), Ordering::Less);
        assert_eq!(compare(&Value::Null, &Value::Integer(0), Coll::Binary), Ordering::Less);
        assert_eq!(compare(&Value::Text("a".into()), &Value::Integer(9), Coll::Binary), Ordering::Greater);
        assert_eq!(compare(&Value::Text("ABC".into()), &Value::Text("abc".into()), Coll::NoCase), Ordering::Equal);
    }
}
