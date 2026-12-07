//! MySQL's date functions and GREATEST / LEAST, for SQL that comes through the MySQL server
//! (docs/dialect.md): YEAR, MONTH, DAY / DAYOFMONTH, DATEDIFF, DATE_FORMAT, LAST_DAY, and
//! DATE_ADD / DATE_SUB, which the server's translator turns into `phai_date_add(date, n, 'UNIT')`.
//!
//! Written from MySQL 8.0's manual (never its code) and checked against MySQL 8.0.27's answers
//! (the tests below). As MySQL does in a SELECT, a value that isn't a valid date gives NULL: a
//! month or day out of range ('2026-02-30', '0000-00-00'), text that isn't a date.

use crate::error::{Error, Result};
use crate::value::Value;

/// Whether `name` is one of these.
pub(crate) fn is_mysql(name: &str) -> bool {
    matches!(name, "year" | "month" | "day" | "dayofmonth" | "datediff" | "date_format" | "last_day" | "phai_date_add" | "greatest" | "least" | "phai_tz_offset" | "hour" | "minute" | "second" | "phai_store_date" | "phai_text" | "phai_decimal" | "phai_store_decimal" | "phai_signed" | "truncate" | "phai_mod")
}

/// A date and time as MySQL reads one from a value.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dt {
    y: i64,
    m: i64,
    d: i64,
    hh: i64,
    mi: i64,
    ss: i64,
    us: i64,
    /// Whether it has a time part (a DATETIME rather than a DATE).
    time: bool,
    /// Whether it was written with a fraction of a second.
    frac: bool,
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if leap(y) {
                29
            } else {
                28
            }
        }
    }
}

/// Days since 1970-01-01 of a date in the proleptic Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

/// A two-digit year as MySQL reads it: 70-99 are 1970-1999, 00-69 are 2000-2069.
fn year2(y: i64) -> i64 {
    if y < 70 {
        2000 + y
    } else {
        1900 + y
    }
}

fn valid(t: Dt) -> Option<Dt> {
    let ok = (0..=9999).contains(&t.y) && (1..=12).contains(&t.m) && t.d >= 1 && t.d <= month_days(t.y, t.m) && (0..=23).contains(&t.hh) && (0..=59).contains(&t.mi) && (0..=59).contains(&t.ss);
    ok.then_some(t)
}

/// Digits only, as a number or text of 6, 8, 12 or 14 digits: YYMMDD, YYYYMMDD, and with HHMMSS.
fn from_digits(s: &str) -> Option<Dt> {
    let n = |a: usize, b: usize| s[a..b].parse::<i64>().ok();
    let (date, rest) = match s.len() {
        6 | 12 => ((year2(n(0, 2)?), n(2, 4)?, n(4, 6)?), 6),
        8 | 14 => ((n(0, 4)?, n(4, 6)?, n(6, 8)?), 8),
        _ => return None,
    };
    let time = s.len() > rest;
    let (hh, mi, ss) = if time { (n(rest, rest + 2)?, n(rest + 2, rest + 4)?, n(rest + 4, rest + 6)?) } else { (0, 0, 0) };
    valid(Dt { y: date.0, m: date.1, d: date.2, hh, mi, ss, us: 0, time, frac: false })
}

/// A date and time from text: year, month and day separated by any punctuation, then a time
/// after a space or T (hours, minutes, seconds, a fraction), as MySQL's relaxed format.
fn from_text(s: &str) -> Option<Dt> {
    let s = s.trim();
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        return from_digits(s);
    }
    let b = s.as_bytes();
    let mut i = 0;
    let num = |i: &mut usize| -> Option<(i64, usize)> {
        let st = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        (*i > st && *i - st <= 9).then(|| (s[st..*i].parse().unwrap_or(0), *i - st))
    };
    let (y, ylen) = num(&mut i)?;
    let y = if ylen <= 2 { year2(y) } else { y };
    let mut part = [0i64; 2];
    for p in &mut part {
        if i >= b.len() || !b[i].is_ascii_punctuation() {
            return None;
        }
        i += 1;
        *p = num(&mut i)?.0;
    }
    let mut t = Dt { y, m: part[0], d: part[1], hh: 0, mi: 0, ss: 0, us: 0, time: false, frac: false };
    if i < b.len() && (b[i] == b' ' || b[i] == b'T') {
        while i < b.len() && (b[i] == b' ' || b[i] == b'T') {
            i += 1;
        }
        if i < b.len() {
            t.time = true;
            t.hh = num(&mut i)?.0;
            if i < b.len() && b[i] == b':' {
                i += 1;
                t.mi = num(&mut i)?.0;
                if i < b.len() && b[i] == b':' {
                    i += 1;
                    t.ss = num(&mut i)?.0;
                    if i < b.len() && b[i] == b'.' {
                        i += 1;
                        let st = i;
                        while i < b.len() && b[i].is_ascii_digit() {
                            i += 1;
                        }
                        let f = &s[st..i.min(st + 6)];
                        t.us = format!("{f:0<6}").parse().unwrap_or(0);
                        t.frac = true;
                    }
                }
            }
        }
    }
    if s[i..].trim().is_empty() {
        valid(t)
    } else {
        None
    }
}

/// A value as a date and time; None when it isn't one (or is NULL).
fn dt(v: &Value) -> Option<Dt> {
    match v {
        Value::Null => None,
        Value::Integer(n) if *n >= 0 => from_digits(&n.to_string()),
        Value::Integer(_) => None,
        Value::Real(r) if r.fract() == 0.0 && *r >= 0.0 && *r < 1e15 => from_digits(&(*r as i64).to_string()),
        Value::Real(_) => None,
        Value::Text(s) => from_text(s),
        Value::Blob(b) => from_text(&String::from_utf8_lossy(b)),
    }
}

fn date_text(t: &Dt) -> String {
    format!("{:04}-{:02}-{:02}", t.y, t.m, t.d)
}

fn datetime_text(t: &Dt) -> String {
    let mut s = format!("{} {:02}:{:02}:{:02}", date_text(t), t.hh, t.mi, t.ss);
    if t.frac {
        s.push_str(&format!(".{:06}", t.us));
    }
    s
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// DATE_FORMAT's specifiers (MySQL's manual, "DATE_FORMAT(date, format)"). The week numbers
/// (%U %u %V %v %X %x) are not done: refused.
fn format(t: &Dt, f: &str) -> Result<String> {
    let mut out = String::new();
    let mut it = f.chars();
    let h12 = if t.hh % 12 == 0 { 12 } else { t.hh % 12 };
    let ampm = if t.hh < 12 { "AM" } else { "PM" };
    let wd = (days_from_civil(t.y, t.m, t.d) + 4).rem_euclid(7) as usize;
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(s) = it.next() else {
            out.push('%');
            break;
        };
        match s {
            'a' => out.push_str(&DAYS[wd][..3]),
            'b' => out.push_str(&MONTHS[t.m as usize - 1][..3]),
            'c' => out.push_str(&t.m.to_string()),
            'D' => {
                let suf = match (t.d % 100, t.d % 10) {
                    (11..=13, _) => "th",
                    (_, 1) => "st",
                    (_, 2) => "nd",
                    (_, 3) => "rd",
                    _ => "th",
                };
                out.push_str(&format!("{}{suf}", t.d));
            }
            'd' => out.push_str(&format!("{:02}", t.d)),
            'e' => out.push_str(&t.d.to_string()),
            'f' => out.push_str(&format!("{:06}", t.us)),
            'H' => out.push_str(&format!("{:02}", t.hh)),
            'h' | 'I' => out.push_str(&format!("{h12:02}")),
            'i' => out.push_str(&format!("{:02}", t.mi)),
            'j' => out.push_str(&format!("{:03}", days_from_civil(t.y, t.m, t.d) - days_from_civil(t.y, 1, 1) + 1)),
            'k' => out.push_str(&t.hh.to_string()),
            'l' => out.push_str(&h12.to_string()),
            'M' => out.push_str(MONTHS[t.m as usize - 1]),
            'm' => out.push_str(&format!("{:02}", t.m)),
            'p' => out.push_str(ampm),
            'r' => out.push_str(&format!("{h12:02}:{:02}:{:02} {ampm}", t.mi, t.ss)),
            'S' | 's' => out.push_str(&format!("{:02}", t.ss)),
            'T' => out.push_str(&format!("{:02}:{:02}:{:02}", t.hh, t.mi, t.ss)),
            'W' => out.push_str(DAYS[wd]),
            'w' => out.push_str(&wd.to_string()),
            'Y' => out.push_str(&format!("{:04}", t.y)),
            'y' => out.push_str(&format!("{:02}", t.y % 100)),
            'U' | 'u' | 'V' | 'v' | 'X' | 'x' => return Err(Error::Unsupported(format!("DATE_FORMAT's week numbers (%{s})"))),
            other => out.push(other),
        }
    }
    Ok(out)
}

/// DATE_ADD's amount: a whole number (text or a number); NULL stays NULL.
fn amount(v: &Value) -> Option<i64> {
    match v {
        Value::Null => None,
        Value::Integer(n) => Some(*n),
        Value::Real(r) => Some(r.round() as i64),
        v => super::convert::to_text(v).and_then(|s| s.trim().parse::<f64>().ok()).map(|r| r.round() as i64),
    }
}

/// `t` moved by `n` of `unit`, as DATE_ADD does: a DATE stays a DATE for days and longer; by
/// months the day is cut to the month's last; outside years 0-9999, NULL.
fn add(t: Dt, n: i64, unit: &str) -> Result<Option<Dt>> {
    let months = match unit {
        "MONTH" => Some(n),
        "QUARTER" => n.checked_mul(3),
        "YEAR" => n.checked_mul(12),
        _ => None,
    };
    if matches!(unit, "MONTH" | "QUARTER" | "YEAR") {
        let Some(k) = months.and_then(|k| (t.y * 12 + t.m - 1).checked_add(k)) else { return Ok(None) };
        let (y, m) = (k.div_euclid(12), k.rem_euclid(12) + 1);
        if !(0..=9999).contains(&y) {
            return Ok(None);
        }
        return Ok(Some(Dt { y, m, d: t.d.min(month_days(y, m)), ..t }));
    }
    let secs = match unit {
        "SECOND" => 1,
        "MINUTE" => 60,
        "HOUR" => 3600,
        "DAY" => 86_400,
        "WEEK" => 604_800,
        _ => return Err(Error::Unsupported(format!("DATE_ADD / DATE_SUB by {unit}"))),
    };
    let Some(by) = n.checked_mul(secs) else { return Ok(None) };
    let now = days_from_civil(t.y, t.m, t.d) * 86_400 + t.hh * 3600 + t.mi * 60 + t.ss;
    let Some(then) = now.checked_add(by) else { return Ok(None) };
    let (y, m, d) = civil_from_days(then.div_euclid(86_400));
    let s = then.rem_euclid(86_400);
    if !(0..=9999).contains(&y) {
        return Ok(None);
    }
    let time = t.time || matches!(unit, "SECOND" | "MINUTE" | "HOUR");
    Ok(Some(Dt { y, m, d, hh: s / 3600, mi: s / 60 % 60, ss: s % 60, time, ..t }))
}

fn arity(name: &str, a: &[Value], ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Sql(format!("wrong number of arguments to function {name}() ({} given)", a.len())))
    }
}

/// GREATEST / LEAST as MySQL compares (its manual): NULL if any argument is NULL; all integers as
/// integers; numbers as doubles (the result a real, as MySQL's decimal); with any text, all as
/// text (GREATEST(5, '10') is '5'), byte by byte as phai-sql's binary collation.
fn extreme(a: &[Value], greatest: bool) -> Value {
    if a.iter().any(|v| matches!(v, Value::Null)) {
        return Value::Null;
    }
    let better = |o: std::cmp::Ordering| if greatest { o.is_gt() } else { o.is_lt() };
    if a.iter().all(|v| matches!(v, Value::Integer(_))) {
        let ints = a.iter().map(|v| if let Value::Integer(i) = v { *i } else { 0 });
        return Value::Integer(if greatest { ints.max().unwrap_or(0) } else { ints.min().unwrap_or(0) });
    }
    if a.iter().all(|v| matches!(v, Value::Integer(_) | Value::Real(_))) {
        let mut best = f64::NAN;
        for v in a {
            let x = match v {
                Value::Integer(i) => *i as f64,
                Value::Real(r) => *r,
                _ => unreachable!(),
            };
            if best.is_nan() || better(x.total_cmp(&best)) {
                best = x;
            }
        }
        return Value::Real(best);
    }
    let texts: Vec<String> = a.iter().map(|v| super::convert::to_text(v).unwrap_or_default()).collect();
    let mut best = &texts[0];
    for t in &texts[1..] {
        if better(t.as_bytes().cmp(best.as_bytes())) {
            best = t;
        }
    }
    Value::Text(best.clone())
}

/// One of these functions' value.
pub(crate) fn call(name: &str, a: &[Value]) -> Result<Value> {
    Ok(match name {
        "year" | "month" | "day" | "dayofmonth" => {
            arity(name, a, a.len() == 1)?;
            match dt(&a[0]) {
                None => Value::Null,
                Some(t) => Value::Integer(match name {
                    "year" => t.y,
                    "month" => t.m,
                    _ => t.d,
                }),
            }
        }
        // HOUR, MINUTE, SECOND of a date and time (a date alone: 0).
        "hour" | "minute" | "second" => {
            arity(name, a, a.len() == 1)?;
            match dt(&a[0]) {
                None => Value::Null,
                Some(t) => Value::Integer(match name {
                    "hour" => t.hh,
                    "minute" => t.mi,
                    _ => t.ss,
                }),
            }
        }
        "datediff" => {
            arity(name, a, a.len() == 2)?;
            match (dt(&a[0]), dt(&a[1])) {
                (Some(x), Some(y)) => Value::Integer(days_from_civil(x.y, x.m, x.d) - days_from_civil(y.y, y.m, y.d)),
                _ => Value::Null,
            }
        }
        "date_format" => {
            arity(name, a, a.len() == 2)?;
            match (dt(&a[0]), &a[1]) {
                (Some(t), f) if !matches!(f, Value::Null) => Value::Text(format(&t, &super::convert::to_text(f).unwrap_or_default())?),
                _ => Value::Null,
            }
        }
        "last_day" => {
            arity(name, a, a.len() == 1)?;
            match dt(&a[0]) {
                None => Value::Null,
                Some(t) => Value::Text(date_text(&Dt { d: month_days(t.y, t.m), ..t })),
            }
        }
        "phai_date_add" => {
            arity(name, a, a.len() == 3)?;
            let unit = super::convert::to_text(&a[2]).unwrap_or_default().to_ascii_uppercase();
            match (dt(&a[0]), amount(&a[1])) {
                (Some(t), Some(n)) => match add(t, n, &unit)? {
                    Some(r) => Value::Text(if r.time { datetime_text(&r) } else { date_text(&r) }),
                    None => Value::Null,
                },
                _ => {
                    // Still refuse a unit not done, even for NULL.
                    add(Dt { y: 2000, m: 1, d: 1, hh: 0, mi: 0, ss: 0, us: 0, time: false, frac: false }, 0, &unit)?;
                    Value::Null
                }
            }
        }
        "greatest" | "least" => {
            arity(name, a, a.len() >= 2)?;
            extreme(a, name == "greatest")
        }
        // The server's time zone in seconds east of UTC (UNIX_TIMESTAMP takes it off).
        "phai_tz_offset" => {
            arity(name, a, a.is_empty())?;
            Value::Integer(super::datetime::now_offset())
        }
        // A value going into a DATE (fsp -1), DATETIME or TIMESTAMP(fsp) column, as MySQL stores
        // it; a value that isn't a date as it was, for the column's CHECK to refuse.
        "phai_store_date" => {
            arity(name, a, a.len() == 2)?;
            let fsp = amount(&a[1]).unwrap_or(0);
            match store(&a[0], fsp) {
                Some(s) => Value::Text(s),
                None => a[0].clone(),
            }
        }
        // A value as MySQL's CONCAT takes it: a REAL as MySQL writes a DOUBLE (7.0 is `7`,
        // shortest digits, an exponent past 1e15 and under 1e-4), anything else as it is.
        "phai_text" => {
            arity(name, a, a.len() == 1)?;
            match &a[0] {
                Value::Real(r) => Value::Text(double_text(*r)),
                v => v.clone(),
            }
        }
        // A DECIMAL(p,s) column's value as MySQL writes it into text (CONCAT): s digits after the
        // point (src/server/mysql/decimals.rs puts it around such a column).
        "phai_decimal" => {
            arity(name, a, a.len() == 2)?;
            let s = amount(&a[1]).unwrap_or(0).clamp(0, 30) as u8;
            match &a[0] {
                v @ (Value::Integer(_) | Value::Real(_)) => Value::Text(decimal_text(v, s)),
                v => v.clone(),
            }
        }
        // A value going into a DECIMAL(p,s) column (or CAST to one), as MySQL stores it
        // ([`store_decimal`]): phai_store_decimal(x, p, s, column, ignore). The errors are MySQL's
        // 1264 and 1366 (the server gives them their numbers).
        "phai_store_decimal" => {
            arity(name, a, a.len() == 5)?;
            let p = amount(&a[1]).unwrap_or(10).clamp(1, 65) as u32;
            let s = amount(&a[2]).unwrap_or(0).clamp(0, 30).min(i64::from(p)) as u8;
            let col = super::convert::to_text(&a[3]).unwrap_or_default();
            match store_decimal(&a[0], p, s, amount(&a[4]) == Some(1)) {
                Ok(v) => v,
                Err(DecErr::Range) => return Err(Error::Sql(format!("Out of range value for column '{col}' at row 1"))),
                Err(DecErr::NotNumber) => return Err(Error::Sql(format!("Incorrect decimal value: '{}' for column '{col}' at row 1", super::convert::to_text(&a[0]).unwrap_or_default()))),
                Err(DecErr::Inexact(digits)) => {
                    let into = if col.is_empty() { format!("CAST(... AS DECIMAL({p},{s}))") } else { format!("column '{col}'") };
                    return Err(Error::Unsupported(format!(
                        "{digits} for {into}: a DECIMAL is kept as SQLite's REAL here, exact to about 15 significant digits, and this value has more (it would read back changed); a whole number up to 9223372036854775807 is kept exactly"
                    )));
                }
            }
        }
        // CAST(x AS SIGNED / UNSIGNED): phai_signed(x, how, unsigned), `how` saying what x is in
        // MySQL, which rounds a DECIMAL half away from zero (2.5 is 3), a DOUBLE half to even
        // (2.5e0 is 2), and reads a text's leading integer ('2.5' is 2, 'abc' 0): 1 a DECIMAL or
        // an integer, 2 a DOUBLE, 0 a text, 3 not known (a number ending in .5 is then refused,
        // never rounded the wrong way). A number past BIGINT's range is its nearest end, as
        // MySQL's (with its warning).
        "phai_signed" => {
            arity(name, a, a.len() == 3)?;
            let how = amount(&a[1]).unwrap_or(3);
            let n = match &a[0] {
                Value::Null => return Ok(Value::Null),
                Value::Integer(i) => *i,
                Value::Real(r) if r.is_nan() => 0,
                Value::Real(r) => {
                    let v = match how {
                        2 => r.round_ties_even(),
                        3 if r.fract().abs() == 0.5 => {
                            return Err(Error::Unsupported(
                                "CAST(... AS SIGNED) of a number ending in .5 whose MySQL type can't be told here (MySQL rounds a DECIMAL up, a DOUBLE to even): CAST it to DECIMAL first, or ROUND it".into(),
                            ))
                        }
                        _ => r.round(),
                    };
                    v as i64 // saturates at BIGINT's ends
                }
                v => {
                    let t = super::convert::to_text(v).unwrap_or_default();
                    let t = t.trim_start();
                    let (neg, digits) = match t.as_bytes().first() {
                        Some(b'-') => (true, &t[1..]),
                        Some(b'+') => (false, &t[1..]),
                        _ => (false, t),
                    };
                    let end = digits.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
                    let v: i128 = digits[..end].parse().unwrap_or(if end > 0 { i128::MAX } else { 0 });
                    let v = if neg { -v } else { v };
                    v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
                }
            };
            if amount(&a[2]) == Some(1) && n < 0 {
                return Err(Error::Unsupported("CAST of a negative number AS UNSIGNED (MySQL's answer, 2^64 less it, is past phai-sql's integers)".into()));
            }
            Value::Integer(n)
        }
        // MySQL's `a % b`, `a MOD b`, MOD(a, b): the remainder with a's sign, of integers an
        // integer, else of the numbers as they are (0.13 % 7 is 0.13; SQLite's `%` takes both
        // as integers first). NULL for a zero divisor or a NULL, as MySQL's.
        "phai_mod" => {
            arity(name, a, a.len() == 2)?;
            let num = |v: &Value| match v {
                Value::Null => None,
                Value::Integer(_) | Value::Real(_) => Some(v.clone()),
                v => number_in(&super::convert::to_text(v).unwrap_or_default(), true),
            };
            match (num(&a[0]), num(&a[1])) {
                (Some(Value::Integer(x)), Some(Value::Integer(y))) if y != 0 => Value::Integer(x.wrapping_rem(y)),
                (Some(x), Some(y)) => {
                    let f = |v: Value| if let Value::Integer(i) = v { i as f64 } else if let Value::Real(r) = v { r } else { 0.0 };
                    let (x, y) = (f(x), f(y));
                    if y == 0.0 {
                        Value::Null
                    } else {
                        Value::Real(x % y)
                    }
                }
                _ => Value::Null,
            }
        }
        // MySQL's TRUNCATE(x, n): x cut toward zero to n digits after the point (n < 0: whole
        // tens, hundreds... cut too). An integer stays one; a text is read as a number.
        "truncate" => {
            arity(name, a, a.len() == 2)?;
            let Some(n) = amount(&a[1]) else { return Ok(Value::Null) };
            match &a[0] {
                Value::Null => Value::Null,
                Value::Integer(i) if n >= 0 => Value::Integer(*i),
                Value::Integer(i) => match 10i64.checked_pow(n.unsigned_abs().min(30) as u32) {
                    Some(m) => Value::Integer(i / m * m),
                    None => Value::Integer(0),
                },
                v => {
                    let r = match v {
                        Value::Real(r) => *r,
                        v => match number_in(&super::convert::to_text(v).unwrap_or_default(), true) {
                            Some(Value::Integer(i)) => i as f64,
                            Some(Value::Real(r)) => r,
                            _ => 0.0,
                        },
                    };
                    if !r.is_finite() {
                        return Ok(Value::Real(r));
                    }
                    Value::Real(cut(&format!("{r}"), n).parse().unwrap_or(0.0))
                }
            }
        }
        _ => return Err(Error::Sql(format!("no such function: {name}"))),
    })
}

/// A number written out in full, cut toward zero to `n` digits after the point (n < 0: the
/// last -n digits before it made 0).
fn cut(t: &str, n: i64) -> String {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let body = if n >= 0 {
        let f = &frac[..frac.len().min(n as usize)];
        if f.is_empty() {
            int.to_string()
        } else {
            format!("{int}.{f}")
        }
    } else {
        let k = (n.unsigned_abs() as usize).min(int.len());
        format!("{}{}", &int[..int.len() - k], "0".repeat(k))
    };
    let body = if body.is_empty() { "0".to_string() } else { body };
    if neg && body.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        format!("-{body}")
    } else {
        body
    }
}

/// A number in a text as MySQL reads one into a number: spaces around it allowed, an optional
/// sign, digits with an optional point, an optional exponent. Anything else (`''`, `1.5x`,
/// `abc`) isn't one: None, or with `prefix` (INSERT IGNORE's way, and TRUNCATE's) the number its
/// start holds, 0 when none.
pub(crate) fn number_in(t: &str, prefix: bool) -> Option<Value> {
    let (num, whole) = number_span(t, prefix)?;
    if num.is_empty() {
        return Some(Value::Integer(0));
    }
    if whole {
        if let Ok(n) = num.parse::<i64>() {
            return Some(Value::Integer(n));
        }
    }
    num.parse::<f64>().ok().map(Value::Real)
}

/// The number [`number_in`] reads, as written (`""` when `prefix` finds none), and whether it is
/// whole (no point, no exponent).
fn number_span(t: &str, prefix: bool) -> Option<(&str, bool)> {
    let t = t.trim_matches(|c: char| c.is_ascii_whitespace());
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i = 1;
    }
    let start_digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - start_digits;
    let mut whole = true;
    if i < b.len() && b[i] == b'.' {
        whole = false;
        i += 1;
        let f = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        digits += i - f;
    }
    if digits > 0 && i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let e = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > e {
            whole = false;
            i = j;
        }
    }
    if digits == 0 {
        return prefix.then_some(("", true));
    }
    if i < b.len() && !prefix {
        return None;
    }
    Some((&t[..i], whole))
}

/// A number as written (`-1.5e3`, `+.25`, `007`) in plain digits, exactly (`-1500`, `0.25`,
/// `7`): no binary rounding on the way. None past an exponent of 200 either way (no DECIMAL
/// holds such a number; the REAL it reads as says what it is), so `1e999999999` makes no
/// billion zeros.
fn plain_digits(num: &str) -> Option<String> {
    let (neg, rest) = match num.as_bytes().first() {
        Some(b'-') => (true, &num[1..]),
        Some(b'+') => (false, &num[1..]),
        _ => (false, num),
    };
    let (mant, exp) = match rest.find(['e', 'E']) {
        Some(k) => (&rest[..k], rest[k + 1..].parse::<i64>().ok()?),
        None => (rest, 0),
    };
    if exp.abs() > 200 {
        return None;
    }
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let digits: String = int.chars().chain(frac.chars()).collect();
    // The point's place among the digits, moved by the exponent.
    let point = int.len() as i64 + exp;
    let (int, frac) = if point <= 0 {
        (String::new(), "0".repeat(point.unsigned_abs() as usize) + &digits)
    } else if point as usize >= digits.len() {
        (digits.clone() + &"0".repeat(point as usize - digits.len()), String::new())
    } else {
        (digits[..point as usize].to_string(), digits[point as usize..].to_string())
    };
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    let mut out = String::with_capacity(int.len() + frac.len() + 3);
    if neg {
        out.push('-');
    }
    out.push_str(if int.is_empty() { "0" } else { int });
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    Some(out)
}

/// Why a value can't go into a DECIMAL column ([`store_decimal`]).
#[derive(Debug, PartialEq)]
pub(crate) enum DecErr {
    /// Past the column's p - s digits before the point: MySQL's 1264.
    Range,
    /// Not a number: MySQL's 1366.
    NotNumber,
    /// Kept as SQLite's REAL, it would not read back as these digits (more than about 15
    /// significant ones): refused, never stored changed. The digits it should have been.
    Inexact(String),
}

/// A value as MySQL stores it in a DECIMAL(p,s) column: rounded half away from zero to s digits
/// from its shortest digits (0.125 is 0.13, 1.005e0 is 1.01, 0.5 in DECIMAL(4,0) is 1); a text
/// read as a number (' 1.5 ' is 1.50). Err(true): past the column's p - s digits before the
/// point after rounding (MySQL's 1264, 999.995 in DECIMAL(5,2)); Err(false): not a number
/// (1366). With `ignore` (INSERT IGNORE, UPDATE IGNORE, CAST), MySQL's warning's value instead:
/// the column's nearest end (999.99), a text's leading number (0 when none). An integer comes
/// back for a whole number, a REAL otherwise.
pub(crate) fn store_decimal(v: &Value, p: u32, s: u8, ignore: bool) -> std::result::Result<Value, DecErr> {
    // A text's digits as written, rounded from those (a REAL would have rounded them already:
    // '12345678901234567.89' is not 12345678901234568).
    let from_text = |t: &str| -> std::result::Result<(Value, Option<String>), DecErr> {
        let (num, _) = number_span(t, ignore).ok_or(DecErr::NotNumber)?;
        let n = number_in(t, ignore).ok_or(DecErr::NotNumber)?;
        let exact = if num.is_empty() { None } else { plain_digits(num).filter(|_| !matches!(n, Value::Real(r) if !r.is_finite())) };
        // Past any REAL ('1e999999999'): past every DECIMAL too, never stored as infinity.
        let n = match n {
            Value::Real(r) if r.is_infinite() && !ignore => return Err(DecErr::Range),
            Value::Real(r) if r.is_infinite() => Value::Real(if r > 0.0 { f64::MAX } else { f64::MIN }),
            n => n,
        };
        Ok((n, exact))
    };
    let (n, exact) = match v {
        Value::Null => return Ok(Value::Null),
        Value::Integer(n) => (Value::Integer(*n), None),
        Value::Real(r) if r.is_finite() => (Value::Real(*r), None),
        Value::Real(r) if ignore && !r.is_nan() => (Value::Real(if *r > 0.0 { f64::MAX } else { f64::MIN }), None),
        Value::Real(_) if ignore => (Value::Integer(0), None),
        Value::Real(_) => return Err(DecErr::Range),
        Value::Text(t) => from_text(t)?,
        Value::Blob(b) => from_text(&String::from_utf8_lossy(b))?,
    };
    let text = match &exact {
        Some(x) => round_half_away(x, usize::from(s)),
        None => decimal_text(&n, s),
    };
    let neg = text.starts_with('-');
    let int_len = text.trim_start_matches('-').split('.').next().unwrap_or("").trim_start_matches('0').len();
    let room = (p - u32::from(s)) as usize;
    let text = if int_len > room {
        if !ignore {
            return Err(DecErr::Range);
        }
        let int = if room == 0 { "0".to_string() } else { "9".repeat(room) };
        let end = if s > 0 { format!("{int}.{}", "9".repeat(usize::from(s))) } else { int };
        if neg {
            format!("-{end}")
        } else {
            end
        }
    } else {
        text
    };
    // A REAL worked out (`0.1 + 0.2`, a client's DOUBLE) holds binary noise past about 15
    // significant digits, where MySQL's exact DECIMAL arithmetic would have other digits: those
    // are refused too (0.1 + 0.2 in DECIMAL(30,20) is not 0.30000000000000004000).
    if exact.is_none() && matches!(n, Value::Real(_)) && text.trim_start_matches('-').replace('.', "").trim_start_matches('0').trim_end_matches('0').len() > 15 {
        return Err(DecErr::Inexact(text));
    }
    // A whole number (`100.00`) as an integer, as SQLite keeps it in a NUMERIC column anyway.
    let whole = text.split_once('.').map_or(text.as_str(), |(i, f)| if f.bytes().all(|b| b == b'0') { i } else { "" });
    let stored = match whole.parse::<i64>() {
        Ok(i) => Value::Integer(i),
        Err(_) => Value::Real(text.parse::<f64>().unwrap_or(0.0)),
    };
    // What the column will give back (the server sends it with s digits): the same digits, or
    // refused. A REAL holds about 15 significant digits; a whole number in BIGINT's range all
    // of them.
    if decimal_text(&stored, s) != text {
        return Err(DecErr::Inexact(text));
    }
    Ok(stored)
}

/// A number as MySQL sends a DECIMAL with `scale` digits after the point: `30` as `30.00000`,
/// `5.5` as `5.50000`, rounded to the scale; never `-0.00`.
pub(crate) fn decimal_text(v: &Value, scale: u8) -> String {
    let s = usize::from(scale);
    let mut t = match v {
        Value::Integer(n) if s == 0 => n.to_string(),
        Value::Integer(n) => format!("{n}.{}", "0".repeat(s)),
        Value::Real(r) => round_half_away(&format!("{r}"), s),
        Value::Text(t) => return t.clone(),
        Value::Blob(b) => return String::from_utf8_lossy(b).into_owned(),
        Value::Null => return String::new(),
    };
    if t.starts_with('-') && t[1..].bytes().all(|b| b == b'0' || b == b'.') {
        t.remove(0);
    }
    t
}

/// A number written out in full (`-12.345`, as Rust's `{}` writes an f64: never an exponent)
/// rounded to `s` digits after the point, half away from zero, as MySQL rounds a value it
/// stores in a DECIMAL: the shortest digits that read back as the number are rounded, so 0.125
/// is 0.13 (as written), not the 0.12 its binary form would give.
pub(crate) fn round_half_away(t: &str, s: usize) -> String {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    if !t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return t.to_string(); // inf, NaN: as they are
    }
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().chain(std::iter::repeat(b'0')).take(s)).collect();
    if frac.as_bytes().get(s).is_some_and(|&d| d >= b'5') {
        let mut i = digits.len();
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
    let point = digits.len() - s;
    let mut out = String::with_capacity(digits.len() + 2);
    if neg && digits.iter().any(|&d| d != b'0') {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&digits[..point]).unwrap_or("0"));
    if s > 0 {
        out.push('.');
        out.push_str(std::str::from_utf8(&digits[point..]).unwrap_or(""));
    }
    out
}

/// A REAL as MySQL writes a DOUBLE: the shortest digits that read back the same, `7` for 7.0,
/// an exponent for very large and very small numbers (1e20, 1.5e-7), `-0` kept.
pub(crate) fn double_text(r: f64) -> String {
    if r.is_nan() {
        return "NaN".into();
    }
    if r.is_infinite() {
        return if r > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let a = r.abs();
    if a != 0.0 && !(1e-4..1e15).contains(&a) {
        return format!("{r:e}");
    }
    format!("{r}")
}

/// A value as MySQL stores it in a DATE column (`fsp` -1) or a DATETIME / TIMESTAMP column with
/// `fsp` digits of a second (0-6): MySQL's relaxed forms ('2026/12/6', '20261206', 20261206,
/// '2026-12-06T10:05') written in its one form; a date alone at 00:00:00; a fraction rounded to
/// the column's digits (MySQL's default, without TIME_TRUNCATE_FRACTIONAL), carrying into the
/// next second, day or year; a time dropped for a DATE (MySQL's Note 1292). None when the value
/// isn't a valid date (or is NULL).
pub(crate) fn store(v: &Value, fsp: i64) -> Option<String> {
    let t = dt(v)?;
    if fsp < 0 {
        return Some(date_text(&t));
    }
    let fsp = fsp.min(6) as u32;
    let unit = 10i64.pow(6 - fsp);
    let us = (t.us + unit / 2) / unit * unit;
    let mut secs = days_from_civil(t.y, t.m, t.d) * 86_400 + t.hh * 3600 + t.mi * 60 + t.ss;
    let us = if us >= 1_000_000 {
        secs += 1;
        us - 1_000_000
    } else {
        us
    };
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    if y > 9999 {
        return None;
    }
    let r = secs.rem_euclid(86_400);
    let mut s = format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", r / 3600, r / 60 % 60, r % 60);
    if fsp > 0 {
        s.push_str(&format!(".{:0w$}", us / unit, w = fsp as usize));
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    fn show(v: Value) -> String {
        match v {
            Value::Null => "NULL".into(),
            Value::Integer(i) => i.to_string(),
            Value::Real(r) => format!("{r:?}"),
            Value::Text(s) => s,
            Value::Blob(_) => "blob".into(),
        }
    }

    fn q(name: &str, a: &[Value]) -> String {
        show(call(name, a).unwrap())
    }

    /// Each stored value is MySQL 8.0.27's for the same INSERT into a DATETIME, a DATE, a
    /// DATETIME(3) and a TIMESTAMP column (mysql client, 2026-12-06).
    #[test]
    fn stored_as_mysql_stores() {
        let n = Value::Integer;
        let cases: &[(Value, i64, Option<&str>)] = &[
            (t("2026-12-06"), 0, Some("2026-12-06 00:00:00")),
            (t("2026-12-06"), -1, Some("2026-12-06")),
            (t("2026-12-06 10:05"), 0, Some("2026-12-06 10:05:00")),
            (t("2026-12-06 10:05"), -1, Some("2026-12-06")),
            (t("2026-12-06 9:5:3"), 0, Some("2026-12-06 09:05:03")),
            (t("2026/12/06"), 0, Some("2026-12-06 00:00:00")),
            (t("20261206"), 0, Some("2026-12-06 00:00:00")),
            (n(20261206), 0, Some("2026-12-06 00:00:00")),
            (n(20261206), -1, Some("2026-12-06")),
            (t("2026-12-06T10:00:00"), 0, Some("2026-12-06 10:00:00")),
            (t("2026-12-06 10:00:00.5"), 0, Some("2026-12-06 10:00:01")),
            (t("2026-12-06 10:00:00.5"), -1, Some("2026-12-06")),
            (t("2026-1-6"), 0, Some("2026-01-06 00:00:00")),
            (t("2026-12-06 "), 0, Some("2026-12-06 00:00:00")),
            (t(""), 0, None),
            (t("2026-02-30"), 0, None),
            (Value::Null, 0, None),
            (t("2026-12-31 23:59:59.9"), 0, Some("2027-01-01 00:00:00")),
            (t("2026-12-06 10:00:00.1234"), 3, Some("2026-12-06 10:00:00.123")),
            (t("2026-12-06 10:00:00.9996"), 3, Some("2026-12-06 10:00:01.000")),
            (t("2026-12-06"), 3, Some("2026-12-06 00:00:00.000")),
        ];
        for (v, fsp, want) in cases {
            assert_eq!(store(v, *fsp).as_deref(), *want, "{v:?} fsp {fsp}");
        }
        assert_eq!(q("phai_store_date", &[t("x"), n(0)]), "x");
    }

    /// Each stored value is MySQL 8.0.27's for the same INSERT into a DECIMAL(5,2) (or a
    /// DECIMAL(4,0)) column, through mysqli (2026-12-07); Err(true) its 1264, Err(false) its 1366.
    #[test]
    fn decimals_stored_as_mysql_stores() {
        let n = Value::Integer;
        let r = Value::Real;
        let cases: &[(Value, u32, u8, std::result::Result<Value, DecErr>)] = &[
            (r(0.125), 5, 2, Ok(r(0.13))),
            (t("0.125"), 5, 2, Ok(r(0.13))),
            (r(1.005), 5, 2, Ok(r(1.01))),
            (r(-0.125), 5, 2, Ok(r(-0.13))),
            (r(999.995), 5, 2, Err(DecErr::Range)),
            (r(999.994), 5, 2, Ok(r(999.99))),
            (t("abc"), 5, 2, Err(DecErr::NotNumber)),
            (t(""), 5, 2, Err(DecErr::NotNumber)),
            (t(" 1.5 "), 5, 2, Ok(r(1.5))),
            (r(100.0), 5, 2, Ok(n(100))),
            (Value::Null, 5, 2, Ok(Value::Null)),
            (r(-999.99), 5, 2, Ok(r(-999.99))),
            (t("1.5x"), 5, 2, Err(DecErr::NotNumber)),
            (r(0.5), 5, 2, Ok(r(0.5))),
            (n(1), 5, 2, Ok(n(1))),
            (r(0.5), 4, 0, Ok(n(1))),
            (r(-0.5), 4, 0, Ok(n(-1))),
            (r(1234.4), 4, 0, Ok(n(1234))),
            (n(12345), 4, 0, Err(DecErr::Range)),
            (t("7.5"), 4, 0, Ok(n(8))),
            (r(1e10), 5, 2, Err(DecErr::Range)),
            (r(f64::INFINITY), 5, 2, Err(DecErr::Range)),
            (t("1e2"), 5, 2, Ok(n(100))),
            (t("-.5"), 5, 2, Ok(r(-0.5))),
            (t("0.001"), 5, 2, Ok(n(0))),
            (t("-0.001"), 5, 2, Ok(n(0))),
        ];
        for (v, p, s, want) in cases {
            assert_eq!(store_decimal(v, *p, *s, false), *want, "{v:?} in ({p},{s})");
        }
        // INSERT IGNORE's (and CAST's) way: the nearest end, a text's leading number.
        assert_eq!(store_decimal(&r(999.995), 5, 2, true), Ok(r(999.99)));
        assert_eq!(store_decimal(&r(-12345.0), 5, 2, true), Ok(r(-999.99)));
        assert_eq!(store_decimal(&t("1.5x"), 5, 2, true), Ok(r(1.5)));
        assert_eq!(store_decimal(&t("abc"), 5, 2, true), Ok(n(0)));
        assert_eq!(store_decimal(&r(0.7), 2, 2, true), Ok(r(0.7)));
        assert_eq!(store_decimal(&r(7.0), 2, 2, true), Ok(r(0.99)));
        assert_eq!(q("phai_store_decimal", &[r(0.125), n(5), n(2), t("d"), n(0)]), "0.13");
        assert_eq!(call("phai_store_decimal", &[r(999.995), n(5), n(2), t("d"), n(0)]).unwrap_err().to_string().contains("Out of range value for column 'd'"), true);
        assert_eq!(call("phai_store_decimal", &[t("abc"), n(5), n(2), t("d"), n(0)]).unwrap_err().to_string().contains("Incorrect decimal value: 'abc' for column 'd'"), true);
        // Past about 15 significant digits a REAL can't keep them: refused, never stored changed
        // (2026-12-07, the owner: refuse the value, not the column). A text's digits are read as
        // written, not through a REAL first.
        let inexact = |d: &str| Err(DecErr::Inexact(d.into()));
        let more: &[(Value, u32, u8, std::result::Result<Value, DecErr>)] = &[
            (t("12345678901234567.89"), 20, 2, inexact("12345678901234567.89")),
            (t("1234567890123.45"), 18, 2, Ok(r(1234567890123.45))),
            (t("9999999999999.99"), 15, 2, Ok(r(9999999999999.99))),
            (t("0.1234567890123456789"), 30, 20, inexact("0.12345678901234567890")),
            (t("0.123456789012345"), 30, 20, Ok(r(0.123456789012345))),
            (t("12345678901234567"), 20, 0, Ok(n(12345678901234567))),
            (t("12345678901234567.00"), 20, 2, Ok(n(12345678901234567))),
            (t("9223372036854775807"), 20, 0, Ok(n(i64::MAX))),
            (t("9223372036854775808"), 20, 0, inexact("9223372036854775808")),
            (t("-12345678901234567.5"), 20, 0, Ok(n(-12345678901234568))),
            (t("1.2345678901234567e3"), 20, 4, Ok(r(1234.5679))),
            (t("1.234567890123456789e3"), 30, 15, inexact("1234.567890123456789")),
            (t("+007.50"), 5, 2, Ok(r(7.5))),
            (t("1e-300"), 5, 2, Ok(n(0))),
            (t("1e999999999"), 5, 2, Err(DecErr::Range)),
            (r(0.1 + 0.2), 30, 20, inexact("0.30000000000000004000")),
            (r(0.1 + 0.2), 30, 15, Ok(r(0.3))),
            (r(0.1), 30, 20, Ok(r(0.1))),
            (r(9007199254740993.0), 20, 0, inexact("9007199254740992")),
            (r(123456789012345.0), 20, 0, Ok(n(123456789012345))),
            (r(1e300), 65, 0, Err(DecErr::Range)),
        ];
        for (v, p, s, want) in more {
            assert_eq!(store_decimal(v, *p, *s, false), *want, "{v:?} in ({p},{s})");
        }
        assert_eq!(store_decimal(&t("12345678901234567.89x"), 20, 2, true), inexact("12345678901234567.89"));
        let e = call("phai_store_decimal", &[t("12345678901234567.89"), n(20), n(2), t("amt"), n(0)]).unwrap_err().to_string();
        assert!(e.contains("12345678901234567.89 for column 'amt'") && e.contains("15 significant digits"), "{e}");
        let e = call("phai_store_decimal", &[t("0.1234567890123456789"), n(30), n(20), t(""), n(1)]).unwrap_err().to_string();
        assert!(e.contains("CAST(... AS DECIMAL(30,20))"), "{e}");
        assert_eq!(plain_digits("-1.5e3").as_deref(), Some("-1500"));
        assert_eq!(plain_digits("+.25").as_deref(), Some("0.25"));
        assert_eq!(plain_digits("007").as_deref(), Some("7"));
        assert_eq!(plain_digits("12.5e-3").as_deref(), Some("0.0125"));
        assert_eq!(plain_digits("1e201"), None);
    }

    /// MySQL 8.0.27's answers (SELECT through mysqli, 2026-12-07).
    #[test]
    fn signed_and_truncate_as_mysql() {
        let n = Value::Integer;
        let r = Value::Real;
        // phai_signed(x, how, unsigned): how 1 DECIMAL, 2 DOUBLE, 0 text, 3 not known.
        let cases: &[(Value, i64, &str)] = &[
            (r(2.5), 1, "3"),
            (r(-2.5), 1, "-3"),
            (r(2.5), 2, "2"),
            (r(-2.5), 2, "-2"),
            (t("2.5"), 0, "2"),
            (r(1.4999), 1, "1"),
            (t("abc"), 0, "0"),
            (Value::Null, 1, "NULL"),
            (n(3), 1, "3"),
            (r(1e30), 2, "9223372036854775807"),
            (t("  -12x"), 0, "-12"),
            (r(2.4), 3, "2"),
        ];
        for (v, how, want) in cases {
            assert_eq!(q("phai_signed", &[v.clone(), n(*how), n(0)]), *want, "{v:?} {how}");
        }
        assert_eq!(q("phai_signed", &[r(2.5), n(1), n(1)]), "3");
        assert!(call("phai_signed", &[r(2.5), n(3), n(0)]).is_err());
        assert!(call("phai_signed", &[n(-1), n(1), n(1)]).is_err());
        let cases: &[(Value, Value, &str)] = &[
            (r(1.999), n(2), "1.99"),
            (r(-1.999), n(2), "-1.99"),
            (r(123.4), n(-1), "120.0"),
            (n(5), n(2), "5"),
            (n(-129), n(-1), "-120"),
            (Value::Null, n(1), "NULL"),
            (r(1.5), Value::Null, "NULL"),
            (t("1.789"), n(1), "1.7"),
            (r(1.25), n(1), "1.2"),
            (r(-0.05), n(1), "0.0"),
            (n(i64::MAX), n(-40), "0"),
        ];
        for (x, d, want) in cases {
            assert_eq!(q("truncate", &[x.clone(), d.clone()]), *want, "{x:?} {d:?}");
        }
        // MOD: MySQL's 0.13 % 7, -7 % 2, 7 % 0, 7.5 MOD 2, '7' % 4.
        let cases: &[(Value, Value, &str)] = &[(r(0.13), n(7), "0.13"), (n(-7), n(2), "-1"), (n(7), n(0), "NULL"), (r(7.5), n(2), "1.5"), (t("7"), n(4), "3"), (n(i64::MIN), n(-1), "0"), (Value::Null, n(1), "NULL"), (r(-7.5), r(2.0), "-1.5")];
        for (x, y, want) in cases {
            assert_eq!(q("phai_mod", &[x.clone(), y.clone()]), *want, "{x:?} {y:?}");
        }
    }

    /// Each answer is MySQL 8.0.27's to the same call (SELECT through mysqli, 2026-12-06).
    #[test]
    fn as_mysql_answers() {
        let cases: &[(&str, &[Value], &str)] = &[
            ("year", &[t("2026-12-06")], "2026"),
            ("year", &[t("2026-12-06 23:59:59")], "2026"),
            ("year", &[t("2026-2-3")], "2026"),
            ("year", &[t("2026-02-30")], "NULL"),
            ("year", &[t("0000-00-00")], "NULL"),
            ("year", &[t("x")], "NULL"),
            ("year", &[Value::Null], "NULL"),
            ("year", &[Value::Integer(20261206)], "2026"),
            ("year", &[t("2026-12-06T10:00:00")], "2026"),
            ("year", &[t("26-12-06")], "2026"),
            ("month", &[t("2026-12-06")], "12"),
            ("hour", &[t("2026-12-06 13:05:09")], "13"),
            ("minute", &[t("2026-12-06 13:05:09")], "5"),
            ("second", &[t("2026-12-06 13:05:09")], "9"),
            ("hour", &[t("2026-12-06")], "0"),
            ("month", &[t("2026-02-30")], "NULL"),
            ("day", &[t("2026-12-06")], "6"),
            ("dayofmonth", &[t("2026-12-31 10:00")], "31"),
            ("datediff", &[t("2026-12-06"), t("2026-12-01")], "5"),
            ("datediff", &[t("2026-12-01"), t("2026-12-06")], "-5"),
            ("datediff", &[t("2026-12-06 23:00"), t("2026-12-01 01:00")], "5"),
            ("datediff", &[t("2024-03-01"), t("2024-02-01")], "29"),
            ("datediff", &[t("2026-12-06"), Value::Null], "NULL"),
            ("datediff", &[t("2026-13-01"), t("2026-12-01")], "NULL"),
            ("datediff", &[t("2000-01-01"), t("1970-01-01")], "10957"),
            ("date_format", &[t("2026-12-06 13:05:09"), t("%Y-%m")], "2026-12"),
            ("date_format", &[t("2026-12-06"), t("%Y-%m-01")], "2026-12-01"),
            ("date_format", &[t("2026-12-06 13:05:09"), t("%Y-%m-%d %H:%i:%s")], "2026-12-06 13:05:09"),
            ("date_format", &[t("2026-12-06 13:05:09"), t("%W %M %b %a %e %c %y %j")], "Sunday December Dec Sun 6 12 26 340"),
            ("date_format", &[t("2026-12-06 13:05:09"), t("%T %r %p %h %I %l %k %S %f")], "13:05:09 01:05:09 PM PM 01 01 1 13 09 000000"),
            ("date_format", &[t("2026-12-06 00:05:09"), t("%r %h %l %p")], "12:05:09 AM 12 12 AM"),
            ("date_format", &[t("2026-12-01"), t("%D")], "1st"),
            ("date_format", &[t("2026-12-02"), t("%D %w")], "2nd 3"),
            ("date_format", &[t("2026-12-03"), t("%D")], "3rd"),
            ("date_format", &[t("2026-12-11"), t("%D")], "11th"),
            ("date_format", &[t("2026-12-12"), t("%D")], "12th"),
            ("date_format", &[t("2026-12-13"), t("%D")], "13th"),
            ("date_format", &[t("2026-12-21"), t("%D")], "21st"),
            ("date_format", &[t("2026-12-22"), t("%D")], "22nd"),
            ("date_format", &[t("2026-12-23"), t("%D")], "23rd"),
            ("date_format", &[t("2026-12-06"), t("%% %q %Z")], "% q Z"),
            ("date_format", &[t("2026-12-06 13:05:09.123456"), t("%f %s")], "123456 09"),
            ("date_format", &[Value::Null, t("%Y")], "NULL"),
            ("date_format", &[t("2026-12-06"), Value::Null], "NULL"),
            ("date_format", &[t("bad"), t("%Y")], "NULL"),
            ("last_day", &[t("2024-02-10")], "2024-02-29"),
            ("last_day", &[t("2026-02-10 10:00:00")], "2026-02-28"),
            ("last_day", &[t("2026-12-06")], "2026-12-31"),
            ("last_day", &[t("2026-04-01")], "2026-04-30"),
            ("last_day", &[Value::Null], "NULL"),
            ("last_day", &[t("2026-02-30")], "NULL"),
            ("phai_date_add", &[t("2026-12-06"), Value::Integer(30), t("DAY")], "2027-01-05"),
            ("phai_date_add", &[t("2026-01-31"), Value::Integer(1), t("MONTH")], "2026-02-28"),
            ("phai_date_add", &[t("2024-02-29"), Value::Integer(1), t("YEAR")], "2025-02-28"),
            ("phai_date_add", &[t("2026-12-06 10:00"), Value::Integer(90), t("MINUTE")], "2026-12-06 11:30:00"),
            ("phai_date_add", &[t("2026-12-06"), Value::Integer(1), t("HOUR")], "2026-12-06 01:00:00"),
            ("phai_date_add", &[t("2026-12-06"), Value::Integer(2), t("WEEK")], "2026-12-20"),
            ("phai_date_add", &[t("2026-11-30"), Value::Integer(1), t("QUARTER")], "2027-02-28"),
            ("phai_date_add", &[t("2026-12-06 23:59:59"), Value::Integer(1), t("SECOND")], "2026-12-07 00:00:00"),
            ("phai_date_add", &[t("2026-12-06"), Value::Integer(-7), t("DAY")], "2026-11-29"),
            ("phai_date_add", &[Value::Null, Value::Integer(1), t("DAY")], "NULL"),
            ("phai_date_add", &[t("2026-12-06"), Value::Null, t("DAY")], "NULL"),
            ("phai_date_add", &[t("bad"), Value::Integer(1), t("DAY")], "NULL"),
            ("phai_date_add", &[t("2026-12-06"), t("3"), t("DAY")], "2026-12-09"),
            // DATE_SUB(x, INTERVAL n u) is phai_date_add(x, -(n), u).
            ("phai_date_add", &[t("2026-03-31"), Value::Integer(-1), t("MONTH")], "2026-02-28"),
            ("phai_date_add", &[t("2026-12-06"), Value::Integer(-30), t("DAY")], "2026-11-06"),
            ("phai_date_add", &[t("2026-01-01 00:00:00"), Value::Integer(-1), t("SECOND")], "2025-12-31 23:59:59"),
            ("greatest", &[Value::Integer(5), t("10")], "5"),
            ("greatest", &[Value::Integer(1), Value::Real(2.5)], "2.5"),
            ("greatest", &[Value::Integer(3), Value::Real(2.5)], "3.0"),
            ("greatest", &[Value::Integer(-3), Value::Integer(0)], "0"),
            ("greatest", &[Value::Integer(0), Value::Integer(-3)], "0"),
            ("greatest", &[Value::Integer(1), Value::Integer(2), Value::Integer(3)], "3"),
            ("least", &[Value::Integer(4), Value::Integer(2)], "2"),
            ("least", &[t("b"), t("a")], "a"),
            ("least", &[t("b"), t("A")], "A"),
            ("greatest", &[Value::Null, Value::Integer(1)], "NULL"),
            ("least", &[Value::Integer(1), Value::Null], "NULL"),
            ("greatest", &[t("2026-12-01"), t("2026-11-30")], "2026-12-01"),
            ("greatest", &[Value::Real(1.5), Value::Real(2.25)], "2.25"),
            ("least", &[Value::Real(1.0), Value::Integer(2)], "1.0"),
        ];
        for (name, args, want) in cases {
            assert_eq!(q(name, args), *want, "{name}({args:?})");
        }
    }

    #[test]
    fn refused() {
        assert!(matches!(call("date_format", &[t("2026-12-06"), t("%U")]), Err(Error::Unsupported(_))));
        assert!(matches!(call("phai_date_add", &[t("2026-12-06"), Value::Integer(1), t("DAY_HOUR")]), Err(Error::Unsupported(_))));
        assert!(call("year", &[]).is_err());
        assert!(call("greatest", &[Value::Integer(1)]).is_err());
    }

    #[test]
    fn days_both_ways() {
        for z in [-800_000, -1, 0, 1, 10957, 20_000, 2_932_896] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
    }
}
