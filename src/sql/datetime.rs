//! date(), time(), datetime(), julianday(), unixepoch() and strftime(), with SQLite's
//! modifiers (sqlite.org/lang_datefunc.html). Times are kept as milliseconds of Julian day, as
//! SQLite keeps them. 'localtime' and 'utc' use the computer's time zone, as SQLite's do.

use super::convert::{text_as_number, to_real, to_text};
use crate::error::{Error, Result};
use crate::value::Value;

const MS_PER_DAY: i64 = 86_400_000;
/// The Julian day of 1970-01-01, in milliseconds.
const UNIX_EPOCH_JD: i64 = 210_866_760_000_000;
const MAX_JD: i64 = 464_269_060_799_999;

#[derive(Clone, Copy)]
struct Dt {
    jd: i64,
    /// The input was a bare number, so 'unixepoch' may reinterpret it.
    raw: Option<f64>,
    subsec: bool,
    /// Known to be UTC ('now', or after 'utc'), or local (after 'localtime'): the same modifier
    /// again changes nothing, as in SQLite.
    utc: bool,
    local: bool,
}

/// The local time zone's offset east of UTC, in seconds, at unix time `t`.
#[cfg(windows)]
fn utc_offset(t: i64) -> Option<i64> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};
    let ticks = (t.checked_add(11_644_473_600)?).checked_mul(10_000_000)?;
    if ticks < 0 {
        return None;
    }
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks as u64 >> 32) as u32 };
    // SAFETY: plain structs filled by the calls; a failure is seen in their result.
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0 {
            return None;
        }
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return None;
        }
        let mut lft: FILETIME = std::mem::zeroed();
        if SystemTimeToFileTime(&local, &mut lft) == 0 {
            return None;
        }
        let l = ((u64::from(lft.dwHighDateTime) << 32) | u64::from(lft.dwLowDateTime)) as i64;
        Some((l - ticks) / 10_000_000)
    }
}

#[cfg(unix)]
fn utc_offset(t: i64) -> Option<i64> {
    let tt = t as libc::time_t;
    // SAFETY: localtime_r fills `tm` or gives NULL.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&tt, &mut tm).is_null() {
            return None;
        }
        Some(tm.tm_gmtoff as i64)
    }
}

#[cfg(not(any(windows, unix)))]
fn utc_offset(_t: i64) -> Option<i64> {
    Some(0)
}

/// SQLite's toLocaltime: a UTC time as local time. Outside 1970 to 2037 (where the system's
/// local time may not work) the year is moved into it, looked up, and moved back, as SQLite does.
fn to_local(jd: i64) -> Result<i64> {
    let (y, m, d) = ymd(jd);
    let (h, mi, s) = hms(jd);
    let in_range = (210_866_760_000_000..=213_014_145_600_000).contains(&jd);
    let (probe, diff) = if in_range { (jd, 0) } else {
        let ny = 2000 + y % 4;
        (compute_jd(ny, m, d, h, mi, s), ny - y)
    };
    let t = probe / 1000 - 210_866_760_000;
    let off = utc_offset(t).ok_or_else(|| Error::Sql("local time unavailable".into()))?;
    let local = probe + off * 1000;
    if diff == 0 {
        return Ok(local);
    }
    let (y2, m2, d2) = ymd(local);
    let (h2, mi2, s2) = hms(local);
    Ok(compute_jd(y2 - diff, m2, d2, h2, mi2, s2))
}

fn compute_jd(mut y: i64, mut m: i64, d: i64, h: i64, mi: i64, s: f64) -> i64 {
    if m <= 2 {
        y -= 1;
        m += 12;
    }
    let a = y / 100;
    let b = 2 - a + a / 4;
    let x1 = 36525 * (y + 4716) / 100;
    let x2 = 30601 * (m + 1) / 1000;
    let jd = ((x1 + x2 + d + b) as f64 - 1524.5) * MS_PER_DAY as f64;
    jd as i64 + h * 3_600_000 + mi * 60_000 + (s * 1000.0 + 0.5) as i64
}

fn ymd(jd: i64) -> (i64, i64, i64) {
    let z = (jd + 43_200_000) / MS_PER_DAY;
    let a = ((z as f64 - 1_867_216.25) / 36_524.25) as i64;
    let a = z + 1 + a - a / 4;
    let b = a + 1524;
    let c = ((b as f64 - 122.1) / 365.25) as i64;
    let d = (36525 * (c & 32767)) / 100;
    let e = ((b - d) as f64 / 30.6001) as i64;
    let x1 = (30.6001 * e as f64) as i64;
    let day = b - d - x1;
    let m = if e < 14 { e - 1 } else { e - 13 };
    let y = if m > 2 { c - 4716 } else { c - 4715 };
    (y, m, day)
}

/// Hours, minutes, and seconds with their fraction.
fn hms(jd: i64) -> (i64, i64, f64) {
    let ms = (jd + 43_200_000) % MS_PER_DAY;
    let h = ms / 3_600_000;
    let m = ms / 60_000 % 60;
    let s = (ms % 60_000) as f64 / 1000.0;
    (h, m, s)
}

fn digits(b: &[u8], at: &mut usize, n: usize) -> Option<i64> {
    let s = b.get(*at..*at + n)?;
    if !s.iter().all(u8::is_ascii_digit) {
        return None;
    }
    *at += n;
    Some(s.iter().fold(0, |v, d| v * 10 + i64::from(d - b'0')))
}

/// HH:MM[:SS[.SSS]] at `at`.
fn parse_hms(b: &[u8], at: &mut usize) -> Option<(i64, i64, f64)> {
    let h = digits(b, at, 2)?;
    if b.get(*at) != Some(&b':') {
        return None;
    }
    *at += 1;
    let m = digits(b, at, 2)?;
    let mut s = 0.0;
    if b.get(*at) == Some(&b':') {
        *at += 1;
        s = digits(b, at, 2)? as f64;
        if b.get(*at) == Some(&b'.') && b.get(*at + 1).is_some_and(u8::is_ascii_digit) {
            *at += 1;
            let start = *at;
            while b.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
            let frac: f64 = format!("0.{}", std::str::from_utf8(&b[start..*at]).ok()?).parse().ok()?;
            s += frac;
        }
    }
    (h < 24 && m < 60 && s < 60.0).then_some((h, m, s))
}

/// A time zone suffix: Z or [+-]HH:MM, as minutes to subtract.
fn parse_tz(b: &[u8], at: &mut usize) -> Option<i64> {
    while b.get(*at) == Some(&b' ') {
        *at += 1;
    }
    match b.get(*at) {
        None => Some(0),
        Some(b'Z' | b'z') => {
            *at += 1;
            Some(0)
        }
        Some(&c @ (b'+' | b'-')) => {
            *at += 1;
            let h = digits(b, at, 2)?;
            if b.get(*at) != Some(&b':') {
                return None;
            }
            *at += 1;
            let m = digits(b, at, 2)?;
            let total = h * 60 + m;
            Some(if c == b'-' { -total } else { total })
        }
        _ => None,
    }
}

fn now_jd() -> i64 {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    ms + UNIX_EPOCH_JD
}

fn from_text(s: &str) -> Option<Dt> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("now") {
        return Some(Dt { jd: now_jd(), raw: None, subsec: false, utc: true, local: false });
    }
    let b = t.as_bytes();
    let mut at = 0;
    // YYYY-MM-DD[ HH:MM[:SS[.SSS]]][tz]
    let neg = b.first() == Some(&b'-');
    if neg {
        at += 1;
    }
    if let Some(y) = digits(b, &mut at, 4) {
        if b.get(at) == Some(&b'-') {
            at += 1;
            let m = digits(b, &mut at, 2)?;
            if b.get(at) != Some(&b'-') {
                return None;
            }
            at += 1;
            let d = digits(b, &mut at, 2)?;
            if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
                return None;
            }
            let (mut h, mut mi, mut sec) = (0, 0, 0.0);
            if matches!(b.get(at), Some(b' ' | b'T')) && b.get(at + 1).is_some_and(u8::is_ascii_digit) {
                at += 1;
                (h, mi, sec) = parse_hms(b, &mut at)?;
            }
            let tz = parse_tz(b, &mut at)?;
            if at != b.len() {
                return None;
            }
            let y = if neg { -y } else { y };
            return Some(Dt { jd: compute_jd(y, m, d, h, mi, sec) - tz * 60_000, raw: None, subsec: false, utc: false, local: false });
        }
    }
    let mut at = 0;
    if let Some((h, mi, sec)) = parse_hms(b, &mut at) {
        let tz = parse_tz(b, &mut at)?;
        if at == b.len() {
            return Some(Dt { jd: compute_jd(2000, 1, 1, h, mi, sec) - tz * 60_000, raw: None, subsec: false, utc: false, local: false });
        }
        return None;
    }
    match text_as_number(t)? {
        Value::Integer(i) => from_number(i as f64),
        Value::Real(r) => from_number(r),
        _ => None,
    }
}

fn from_number(r: f64) -> Option<Dt> {
    let jd = (r * MS_PER_DAY as f64 + 0.5) as i64;
    Some(Dt { jd, raw: Some(r), subsec: false, utc: false, local: false })
}

fn add_months(dt: &mut Dt, months: i64) {
    let (y, m, d) = ymd(dt.jd);
    let (h, mi, s) = hms(dt.jd);
    let total = y * 12 + (m - 1) + months;
    dt.jd = compute_jd(total.div_euclid(12), total.rem_euclid(12) + 1, d, h, mi, s);
}

fn modify(dt: &mut Dt, m: &str) -> Result<bool> {
    let lower = m.trim().to_ascii_lowercase();
    match lower.as_str() {
        "unixepoch" => {
            let Some(r) = dt.raw else { return Ok(false) };
            dt.jd = (r * 1000.0 + if r < 0.0 { -0.5 } else { 0.5 }) as i64 + UNIX_EPOCH_JD;
            dt.raw = None;
            return Ok(true);
        }
        "julianday" | "auto" => {
            dt.raw = None;
            return Ok(true);
        }
        "subsec" | "subsecond" => {
            dt.subsec = true;
            return Ok(true);
        }
        "localtime" => {
            if !dt.local {
                dt.jd = to_local(dt.jd)?;
            }
            dt.utc = false;
            dt.local = true;
            dt.raw = None;
            return Ok(true);
        }
        "utc" => {
            // The UTC time whose local time this is, found as SQLite finds it: a guess, put right
            // by how far its local time misses, up to four times.
            if !dt.utc {
                let orig = dt.jd;
                let mut guess = orig;
                let mut err = 0;
                for _ in 0..4 {
                    guess -= err;
                    err = to_local(guess)? - orig;
                    if err == 0 {
                        break;
                    }
                }
                dt.jd = guess;
            }
            dt.utc = true;
            dt.local = false;
            dt.raw = None;
            return Ok(true);
        }
        "start of day" | "start of month" | "start of year" => {
            let (y, mo, d) = ymd(dt.jd);
            dt.jd = match lower.as_str() {
                "start of day" => compute_jd(y, mo, d, 0, 0, 0.0),
                "start of month" => compute_jd(y, mo, 1, 0, 0, 0.0),
                _ => compute_jd(y, 1, 1, 0, 0, 0.0),
            };
            dt.raw = None;
            return Ok(true);
        }
        _ => {}
    }
    dt.raw = None;
    if let Some(n) = lower.strip_prefix("weekday ") {
        let Ok(n) = n.trim().parse::<i64>() else { return Ok(false) };
        if !(0..=6).contains(&n) {
            return Ok(false);
        }
        let day = (dt.jd + 129_600_000) / MS_PER_DAY % 7;
        let ahead = (n - day).rem_euclid(7);
        dt.jd += ahead * MS_PER_DAY;
        return Ok(true);
    }
    let (num, unit) = match lower.split_once(' ') {
        Some((n, u)) => (n.trim(), u.trim()),
        None => return Ok(false),
    };
    let Ok(r) = num.parse::<f64>() else { return Ok(false) };
    if !num.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) {
        return Ok(false);
    }
    let unit = unit.strip_suffix('s').unwrap_or(unit);
    let rounder = if r < 0.0 { -0.5 } else { 0.5 };
    match unit {
        "day" => dt.jd += (r * MS_PER_DAY as f64 + rounder) as i64,
        "hour" => dt.jd += (r * 3_600_000.0 + rounder) as i64,
        "minute" => dt.jd += (r * 60_000.0 + rounder) as i64,
        "second" => dt.jd += (r * 1000.0 + rounder) as i64,
        "month" => {
            let whole = r.trunc() as i64;
            add_months(dt, whole);
            let frac = r - r.trunc();
            if frac != 0.0 {
                dt.jd += (frac * 30.0 * MS_PER_DAY as f64 + rounder) as i64;
            }
        }
        "year" => {
            let whole = r.trunc() as i64;
            add_months(dt, whole * 12);
            let frac = r - r.trunc();
            if frac != 0.0 {
                dt.jd += (frac * 365.0 * MS_PER_DAY as f64 + rounder) as i64;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The time from a function's arguments, or None for NULL (bad input or modifier).
fn parse_args(args: &[Value]) -> Result<Option<Dt>> {
    let mut dt = match args.first() {
        None => Dt { jd: now_jd(), raw: None, subsec: false, utc: true, local: false },
        Some(Value::Null) => return Ok(None),
        Some(Value::Integer(i)) => match from_number(*i as f64) {
            Some(d) => d,
            None => return Ok(None),
        },
        Some(Value::Real(r)) => match from_number(*r) {
            Some(d) => d,
            None => return Ok(None),
        },
        Some(v) => match from_text(&to_text(v).unwrap_or_default()) {
            Some(d) => d,
            None => return Ok(None),
        },
    };
    for m in args.iter().skip(1) {
        let Some(m) = to_text(m) else { return Ok(None) };
        if !modify(&mut dt, &m)? {
            return Ok(None);
        }
    }
    if !(0..=MAX_JD).contains(&dt.jd) {
        return Ok(None);
    }
    Ok(Some(dt))
}

fn fmt_date(jd: i64) -> String {
    let (y, m, d) = ymd(jd);
    if y < 0 {
        format!("-{:04}-{m:02}-{d:02}", -y)
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

fn fmt_time(jd: i64, subsec: bool) -> String {
    let (h, m, s) = hms(jd);
    if subsec {
        format!("{h:02}:{m:02}:{s:06.3}")
    } else {
        format!("{h:02}:{m:02}:{:02}", s as i64)
    }
}

fn strftime(fmt: &str, dt: &Dt) -> String {
    let jd = dt.jd;
    let (y, mo, d) = ymd(jd);
    let (h, mi, s) = hms(jd);
    let day_of_year = (jd - compute_jd(y, 1, 1, 0, 0, 0.0)) / MS_PER_DAY + 1;
    let weekday = (jd + 129_600_000) / MS_PER_DAY % 7; // 0 = Sunday
    let mut out = String::new();
    let mut it = fmt.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(f) = it.next() else { break };
        match f {
            'd' => out.push_str(&format!("{d:02}")),
            'e' => out.push_str(&format!("{d:2}")),
            'f' => out.push_str(&format!("{s:06.3}")),
            'F' => out.push_str(&fmt_date(jd)),
            'H' => out.push_str(&format!("{h:02}")),
            'k' => out.push_str(&format!("{h:2}")),
            'I' => out.push_str(&format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 })),
            'l' => out.push_str(&format!("{:2}", if h % 12 == 0 { 12 } else { h % 12 })),
            'j' => out.push_str(&format!("{day_of_year:03}")),
            'J' => out.push_str(&super::convert::real_to_text(jd as f64 / MS_PER_DAY as f64).trim_end_matches(".0").to_string()),
            'm' => out.push_str(&format!("{mo:02}")),
            'M' => out.push_str(&format!("{mi:02}")),
            'p' => out.push_str(if h < 12 { "AM" } else { "PM" }),
            'P' => out.push_str(if h < 12 { "am" } else { "pm" }),
            'R' => out.push_str(&format!("{h:02}:{mi:02}")),
            's' => out.push_str(&((jd - UNIX_EPOCH_JD).div_euclid(1000)).to_string()),
            'S' => out.push_str(&format!("{:02}", s as i64)),
            'T' => out.push_str(&format!("{h:02}:{mi:02}:{:02}", s as i64)),
            'u' => out.push_str(&(if weekday == 0 { 7 } else { weekday }).to_string()),
            'w' => out.push_str(&weekday.to_string()),
            'W' => out.push_str(&format!("{:02}", (day_of_year + 6 - (weekday + 6) % 7) / 7)),
            'U' => out.push_str(&format!("{:02}", (day_of_year + 6 - weekday) / 7)),
            'Y' => out.push_str(&format!("{y:04}")),
            '%' => out.push('%'),
            _ => return String::new(),
        }
    }
    out
}

pub fn call(name: &str, args: &[Value]) -> Result<Value> {
    let (fmt, rest): (Option<String>, &[Value]) = if name == "strftime" {
        match args.first() {
            None => return Err(Error::Sql("wrong number of arguments to function strftime()".into())),
            Some(Value::Null) => return Ok(Value::Null),
            Some(f) => (to_text(f), &args[1..]),
        }
    } else {
        (None, args)
    };
    let rest: Vec<Value> = match name {
        "now" | "curdate" | "curtime" => vec![Value::Text("now".into())],
        _ => rest.to_vec(),
    };
    let Some(dt) = parse_args(&rest)? else { return Ok(Value::Null) };
    Ok(match name {
        "date" | "curdate" => Value::Text(fmt_date(dt.jd)),
        "time" | "curtime" => Value::Text(fmt_time(dt.jd, dt.subsec)),
        "datetime" | "now" => Value::Text(format!("{} {}", fmt_date(dt.jd), fmt_time(dt.jd, dt.subsec))),
        "julianday" => Value::Real(dt.jd as f64 / MS_PER_DAY as f64),
        "unixepoch" => {
            if dt.subsec {
                Value::Real((dt.jd - UNIX_EPOCH_JD) as f64 / 1000.0)
            } else {
                Value::Integer((dt.jd - UNIX_EPOCH_JD).div_euclid(1000))
            }
        }
        _ => Value::Text(strftime(&fmt.unwrap_or_default(), &dt)),
    })
}

#[allow(dead_code)]
fn real(v: &Value) -> Option<f64> {
    to_real(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    #[test]
    fn dates_round_trip() {
        assert_eq!(call("date", &[t("2026-11-27")]).unwrap(), t("2026-11-27"));
        assert_eq!(call("datetime", &[t("2026-11-27 07:17:49")]).unwrap(), t("2026-11-27 07:17:49"));
        assert_eq!(call("date", &[t("2026-01-31"), t("+1 month")]).unwrap(), t("2026-03-03"));
        assert_eq!(call("date", &[t("2026-11-27"), t("start of month"), t("-1 day")]).unwrap(), t("2026-10-31"));
        assert_eq!(call("unixepoch", &[t("1970-01-02")]).unwrap(), Value::Integer(86400));
        assert_eq!(call("datetime", &[Value::Integer(1_700_000_000), t("unixepoch")]).unwrap(), t("2023-11-14 22:13:20"));
        assert_eq!(call("julianday", &[t("2000-01-01 12:00:00")]).unwrap(), Value::Real(2451545.0));
        assert_eq!(call("strftime", &[t("%Y/%m/%d %H:%M %j %w"), t("2026-11-27 07:17:49")]).unwrap(), t("2026/11/27 07:17 331 5"));
        assert_eq!(call("date", &[t("not a date")]).unwrap(), Value::Null);
        assert_eq!(call("date", &[t("2026-11-27"), t("weekday 0")]).unwrap(), t("2026-11-29"));
    }
}
