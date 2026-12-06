//! date(), time(), datetime(), julianday(), unixepoch() and strftime(), with SQLite's
//! modifiers (sqlite.org/lang_datefunc.html). A port of SQLite's date.c, line by line: a time is
//! a DateTime as SQLite keeps it (milliseconds of Julian day, and year/month/day and
//! hour/minute/second each valid or not), parsed, modified and printed as date.c does it.
//! 'localtime' and 'utc' use the computer's time zone, as SQLite's do.

use super::convert::to_text;
use crate::error::{Error, Result};
use crate::value::Value;

/// SQLite's DateTime.
#[derive(Clone, Copy, Default)]
struct DateTime {
    /// The Julian day number times 86400000.
    i_jd: i64,
    y: i32,
    mo: i32,
    d: i32,
    h: i32,
    mi: i32,
    /// Time zone offset in minutes.
    tz: i32,
    s: f64,
    valid_jd: bool,
    valid_ymd: bool,
    valid_hms: bool,
    /// Days to take off for 'floor'.
    n_floor: i32,
    /// A raw number is in `s`.
    raw_s: bool,
    is_error: bool,
    use_subsec: bool,
    is_utc: bool,
    is_local: bool,
}

/// sqlite3Isspace: space, tab, newline, vertical tab, form feed, return.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// The byte at `i` of a C string (0 past its end).
fn at(z: &[u8], i: usize) -> u8 {
    z.get(i).copied().unwrap_or(0)
}

/// The C string from `i` on.
fn tail(z: &[u8], i: usize) -> &[u8] {
    z.get(i..).unwrap_or(&[])
}

/// The local time zone's offset east of UTC, in seconds, at unix time `t`: from the C
/// runtime's localtime_s, as SQLite's osLocaltime asks it on Windows (it follows the TZ
/// variable, and the zone's rules as the runtime keeps them, where the Windows calls don't).
#[cfg(windows)]
fn utc_offset(t: i64) -> Option<i64> {
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
    }
    extern "C" {
        fn _localtime64_s(tm: *mut Tm, time: *const i64) -> i32;
    }
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0 };
    // SAFETY: the runtime fills `tm` from `t`, or returns an error number.
    if unsafe { _localtime64_s(&mut tm, &t) } != 0 {
        return None;
    }
    // The local fields read as if they were UTC, less the time itself.
    let (y, m) = (i64::from(tm.year) + 1900, i64::from(tm.mon) + 1);
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + i64::from(tm.mday) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let local = days * 86_400 + i64::from(tm.hour) * 3_600 + i64::from(tm.min) * 60 + i64::from(tm.sec);
    Some(local - t)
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

/// SQLite's getDigits: numbers of fixed width at the start of `z`, by a format of four
/// characters each (digits, minimum, maximum as a letter, separator; the last has none).
/// Returns how many were read.
fn get_digits(z: &[u8], fmt: &[u8], out: &mut [i32]) -> usize {
    const MX: [i32; 6] = [12, 14, 24, 31, 59, 14712];
    let (mut cnt, mut p, mut f) = (0, 0, 0);
    loop {
        let n = fmt[f] - b'0';
        let min = i32::from(fmt[f + 1] - b'0');
        let max = MX[usize::from(fmt[f + 2] - b'a')];
        let next = at(fmt, f + 3);
        let mut val = 0i32;
        for _ in 0..n {
            let c = at(z, p);
            if !c.is_ascii_digit() {
                return cnt;
            }
            val = val * 10 + i32::from(c - b'0');
            p += 1;
        }
        if val < min || val > max || (next != 0 && next != at(z, p)) {
            return cnt;
        }
        out[cnt] = val;
        p += 1;
        cnt += 1;
        f += 4;
        if next == 0 {
            return cnt;
        }
    }
}

/// SQLite's parseTimezone: (+/-)HH:MM or Z, spaces around; true on an error.
fn parse_timezone(z: &[u8], p: &mut DateTime) -> bool {
    let mut i = 0;
    while is_space(at(z, i)) {
        i += 1;
    }
    p.tz = 0;
    let c = at(z, i);
    let sgn = match c {
        b'-' => -1,
        b'+' => 1,
        b'Z' | b'z' => {
            i += 1;
            p.is_local = false;
            p.is_utc = true;
            while is_space(at(z, i)) {
                i += 1;
            }
            return at(z, i) != 0;
        }
        _ => return c != 0,
    };
    i += 1;
    let mut v = [0; 2];
    if get_digits(tail(z, i), b"20b:20e", &mut v) != 2 {
        return true;
    }
    i += 5;
    p.tz = sgn * (v[1] + v[0] * 60);
    if p.tz == 0 {
        p.is_local = false;
        p.is_utc = true;
    }
    while is_space(at(z, i)) {
        i += 1;
    }
    at(z, i) != 0
}

/// SQLite's parseHhMmSs: HH:MM, HH:MM:SS or HH:MM:SS.FFFF, then a time zone; true on an error.
fn parse_hh_mm_ss(z: &[u8], p: &mut DateTime) -> bool {
    let mut v = [0; 2];
    if get_digits(z, b"20c:20e", &mut v) != 2 {
        return true;
    }
    let (h, m) = (v[0], v[1]);
    let mut i = 5;
    let mut s = 0;
    let mut ms = 0.0f64;
    if at(z, i) == b':' {
        i += 1;
        let mut sv = [0; 1];
        if get_digits(tail(z, i), b"20e", &mut sv) != 1 {
            return true;
        }
        s = sv[0];
        i += 2;
        if at(z, i) == b'.' && at(z, i + 1).is_ascii_digit() {
            let mut scale = 1.0;
            i += 1;
            while at(z, i).is_ascii_digit() {
                ms = ms * 10.0 + f64::from(at(z, i) - b'0');
                scale *= 10.0;
                i += 1;
            }
            ms /= scale;
            // Cut off, not rounded (sqlite.org/forum/forumpost/766a2c9231).
            if ms > 0.999 {
                ms = 0.999;
            }
        }
    }
    if h == 24 && (m != 0 || s != 0 || ms != 0.0) {
        return true;
    }
    p.valid_jd = false;
    p.raw_s = false;
    p.valid_hms = true;
    p.h = h;
    p.mi = m;
    p.s = f64::from(s) + ms;
    parse_timezone(tail(z, i), p)
}

fn datetime_error(p: &mut DateTime) {
    *p = DateTime { is_error: true, ..DateTime::default() };
}

/// SQLite's computeJD (Meeus page 61; the Gregorian calendar throughout).
fn compute_jd(p: &mut DateTime) {
    if p.valid_jd {
        return;
    }
    let (mut y, mut m, d);
    if p.valid_ymd {
        y = p.y;
        m = p.mo;
        d = p.d;
    } else {
        y = 2000;
        m = 1;
        let mut dd = 1;
        if p.valid_hms && p.h == 24 {
            p.h = 0;
            dd = 2;
        }
        d = dd;
    }
    if !(-4713..=9999).contains(&y) || p.raw_s {
        datetime_error(p);
        return;
    }
    if m <= 2 {
        y -= 1;
        m += 12;
    }
    let a = (y + 4800) / 100;
    let b = 38 - a + a / 4;
    let x1 = 36525 * (y + 4716) / 100;
    let x2 = 306001 * (m + 1) / 10000;
    p.i_jd = ((f64::from(x1 + x2 + d + b) - 1524.5) * 86_400_000.0) as i64;
    p.valid_jd = true;
    if p.valid_hms {
        p.i_jd += i64::from(p.h * 3_600_000 + p.mi * 60_000) + (p.s * 1000.0 + 0.5) as i64;
        if p.tz != 0 {
            p.i_jd -= i64::from(p.tz) * 60_000;
            p.valid_ymd = false;
            p.valid_hms = false;
            p.tz = 0;
            p.is_utc = true;
            p.is_local = false;
        }
    }
}

fn days_of_month(y: i32, m: i32) -> i32 {
    if (1i32 << m) & 0x15aa != 0 {
        31
    } else if m != 2 {
        30
    } else if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
        29
    } else {
        28
    }
}

/// SQLite's computeFloor: how many days the day of the month runs past the month's end.
fn compute_floor(p: &mut DateTime) {
    let mx = days_of_month(p.y, p.mo);
    p.n_floor = if p.d > mx { p.d - mx } else { 0 };
}

/// SQLite's parseYyyyMmDd: YYYY-MM-DD, then spaces or T, then a time if there is one; true on
/// an error.
fn parse_yyyy_mm_dd(z: &[u8], p: &mut DateTime) -> bool {
    let (neg, mut i) = if at(z, 0) == b'-' { (true, 1) } else { (false, 0) };
    let mut v = [0; 3];
    if get_digits(tail(z, i), b"40f-21a-21d", &mut v) != 3 {
        return true;
    }
    let (mut y, mut m, mut d) = (v[0], v[1], v[2]);
    i += 10;
    while is_space(at(z, i)) || at(z, i) == b'T' {
        i += 1;
    }
    if !parse_hh_mm_ss(tail(z, i), p) {
        if p.h == 24 {
            let mx = days_of_month(y, m);
            p.h = 0;
            d += 1;
            if d > mx {
                d -= mx;
                m += 1;
                if m > 12 {
                    m = 1;
                    y += 1;
                }
            }
        }
    } else if at(z, i) == 0 {
        p.valid_hms = false;
    } else {
        return true;
    }
    p.valid_jd = false;
    p.valid_ymd = true;
    p.y = if neg { -y } else { y };
    p.mo = m;
    p.d = d;
    compute_floor(p);
    if p.tz != 0 {
        compute_jd(p);
    }
    false
}

fn clear_ymd_hms_tz(p: &mut DateTime) {
    p.valid_ymd = false;
    p.valid_hms = false;
    p.tz = 0;
}

thread_local! {
    /// The time of the statement running (sqlite3StmtCurrentTime: read once per statement, so
    /// every 'now' of one statement, its triggers' included, is the same).
    static STMT_NOW: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

thread_local! {
    /// Milliseconds added to the clock's UTC for 'now' on this thread: the MySQL server's time
    /// zone (`Config::time_zone`), set for each connection's thread, so NOW(), CURRENT_TIMESTAMP
    /// and DEFAULT CURRENT_TIMESTAMP give the zone's local time as MySQL does. Zero (UTC, as
    /// SQLite) everywhere else.
    static NOW_OFFSET_MS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// This thread's 'now' in the zone `secs` east of UTC (the MySQL server's connections only).
pub(crate) fn set_now_offset(secs: i64) {
    NOW_OFFSET_MS.with(|o| o.set(secs * 1000));
}

/// The computer's time zone now, in seconds east of UTC (None when the system can't say).
pub(crate) fn local_offset_now() -> Option<i64> {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    utc_offset(t)
}

/// This thread's zone, in seconds east of UTC.
pub(crate) fn now_offset() -> i64 {
    NOW_OFFSET_MS.with(|o| o.get()) / 1000
}

/// A new statement starts: its first 'now' reads the clock again.
pub(crate) fn new_statement() {
    STMT_NOW.with(|n| n.set(None));
}

/// SQLite's setDateTimeToCurrent (the time in milliseconds, as its VFS gives it), once per
/// statement.
fn set_to_current(p: &mut DateTime) {
    let ms = STMT_NOW.with(|n| match n.get() {
        Some(ms) => ms,
        None => {
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            n.set(Some(ms));
            ms
        }
    });
    p.i_jd = ms + NOW_OFFSET_MS.with(|o| o.get()) + 210_866_760_000_000;
    p.valid_jd = true;
    p.is_utc = true;
    p.is_local = false;
    clear_ymd_hms_tz(p);
}

/// SQLite's setRawDateNumber: a Julian day number if it is one, kept raw for 'unixepoch' or
/// 'auto' in any case.
fn set_raw_number(p: &mut DateTime, r: f64) {
    p.s = r;
    p.raw_s = true;
    if (0.0..5_373_484.5).contains(&r) {
        p.i_jd = (r * 86_400_000.0 + 0.5) as i64;
        p.valid_jd = true;
    }
}

/// SQLite's sqlite3AtoF, for what date.c asks of it: the number if all of `z` is one (spaces
/// around allowed), None otherwise. As SQLite, only the first 19 or so digits count.
fn atof(z: &[u8]) -> Option<f64> {
    const LIMIT: u64 = (u64::MAX - 9) / 10;
    let mut i = 0;
    while is_space(at(z, i)) {
        i += 1;
    }
    let mut neg = false;
    if at(z, i) == b'-' {
        neg = true;
        i += 1;
    } else if at(z, i) == b'+' {
        i += 1;
    }
    let mut s: u64 = 0;
    let mut d: i32 = 0;
    let mut seen = false;
    while at(z, i).is_ascii_digit() {
        seen = true;
        s = s * 10 + u64::from(at(z, i) - b'0');
        i += 1;
        if s >= LIMIT {
            while at(z, i).is_ascii_digit() {
                i += 1;
                d += 1;
            }
            break;
        }
    }
    if at(z, i) == b'.' {
        i += 1;
        if at(z, i).is_ascii_digit() {
            while at(z, i).is_ascii_digit() {
                if s < LIMIT {
                    s = s * 10 + u64::from(at(z, i) - b'0');
                    d -= 1;
                }
                i += 1;
            }
        } else if !seen {
            return None;
        }
    } else if !seen {
        return None;
    }
    if matches!(at(z, i), b'e' | b'E') {
        let mark = i;
        i += 1;
        let mut esign = 1;
        if at(z, i) == b'-' {
            esign = -1;
            i += 1;
        } else if at(z, i) == b'+' {
            i += 1;
        }
        if at(z, i).is_ascii_digit() {
            let mut exp: i32 = 0;
            while at(z, i).is_ascii_digit() {
                exp = if exp < 10000 { exp * 10 + i32::from(at(z, i) - b'0') } else { 10000 };
                i += 1;
            }
            d += esign * exp;
        } else {
            i = mark;
        }
    }
    while is_space(at(z, i)) {
        i += 1;
    }
    if at(z, i) != 0 {
        return None;
    }
    // s*10^d, the nearest double (as sqlite3Fp10Convert2 gives it).
    let r = if s == 0 { 0.0 } else { format!("{s}e{d}").parse::<f64>().unwrap_or(0.0) };
    Some(if neg { -r } else { r })
}

/// SQLite's parseDateOrTime; true on an error.
fn parse_date_or_time(z: &[u8], p: &mut DateTime) -> bool {
    if !parse_yyyy_mm_dd(z, p) || !parse_hh_mm_ss(z, p) {
        return false;
    }
    if z.eq_ignore_ascii_case(b"now") {
        set_to_current(p);
        return false;
    }
    if let Some(r) = atof(z) {
        set_raw_number(p, r);
        return false;
    }
    if z.eq_ignore_ascii_case(b"subsec") || z.eq_ignore_ascii_case(b"subsecond") {
        p.use_subsec = true;
        set_to_current(p);
        return false;
    }
    true
}

/// 9999-12-31 23:59:59.999 is Julian day 5373484.4999999.
fn valid_julian_day(i_jd: i64) -> bool {
    (0..=464_269_060_799_999).contains(&i_jd)
}

fn compute_ymd(p: &mut DateTime) {
    if p.valid_ymd {
        return;
    }
    if !p.valid_jd {
        p.y = 2000;
        p.mo = 1;
        p.d = 1;
    } else if !valid_julian_day(p.i_jd) {
        datetime_error(p);
        return;
    } else {
        let z = ((p.i_jd + 43_200_000) / 86_400_000) as i32;
        let alpha = ((f64::from(z) + 32044.75) / 36524.25) as i32 - 52;
        let a = z + 1 + alpha - (alpha + 100) / 4 + 25;
        let b = a + 1524;
        let c = ((f64::from(b) - 122.1) / 365.25) as i32;
        let d = (36525 * (c & 32767)) / 100;
        let e = (f64::from(b - d) / 30.6001) as i32;
        let x1 = (30.6001 * f64::from(e)) as i32;
        p.d = b - d - x1;
        p.mo = if e < 14 { e - 1 } else { e - 13 };
        p.y = if p.mo > 2 { c - 4716 } else { c - 4715 };
    }
    p.valid_ymd = true;
}

fn compute_hms(p: &mut DateTime) {
    if p.valid_hms {
        return;
    }
    compute_jd(p);
    let day_ms = ((p.i_jd + 43_200_000) % 86_400_000) as i32;
    p.s = f64::from(day_ms % 60_000) / 1000.0;
    let day_min = day_ms / 60_000;
    p.mi = day_min % 60;
    p.h = day_min / 60;
    p.raw_s = false;
    p.valid_hms = true;
}

fn compute_ymd_hms(p: &mut DateTime) {
    compute_ymd(p);
    compute_hms(p);
}

/// SQLite's toLocaltime: a UTC time as local time. Outside 1970 to 2038 (where the system's
/// local time may not work) the year is moved into it, looked up, and moved back.
fn to_localtime(p: &mut DateTime) -> Result<()> {
    compute_jd(p);
    let (t, year_diff) = if p.i_jd < 2_108_667_600 * 100_000 || p.i_jd > 2_130_141_456 * 100_000 {
        let mut x = *p;
        compute_ymd_hms(&mut x);
        let diff = (2000 + x.y % 4) - x.y;
        x.y += diff;
        x.valid_jd = false;
        compute_jd(&mut x);
        (x.i_jd / 1000 - 21_086_676 * 10_000, diff)
    } else {
        (p.i_jd / 1000 - 21_086_676 * 10_000, 0)
    };
    // localtime(): the local wall clock of unix time t, to the second.
    let off = utc_offset(t).ok_or_else(|| Error::Sql("local time unavailable".into()))?;
    let mut tm = DateTime { i_jd: (t + off + 21_086_676 * 10_000) * 1000, valid_jd: true, ..DateTime::default() };
    compute_ymd_hms(&mut tm);
    if tm.is_error {
        return Err(Error::Sql("local time unavailable".into()));
    }
    p.y = tm.y - year_diff;
    p.mo = tm.mo;
    p.d = tm.d;
    p.h = tm.h;
    p.mi = tm.mi;
    p.s = tm.s.trunc() + (p.i_jd % 1000) as f64 * 0.001;
    p.valid_ymd = true;
    p.valid_hms = true;
    p.valid_jd = false;
    p.raw_s = false;
    p.tz = 0;
    p.is_error = false;
    Ok(())
}

/// SQLite's aXformType: unit name, the largest amount (a C float), seconds per unit.
const XFORMS: [(&[u8], f32, f32); 6] = [
    (b"second", 4.6427e+14, 1.0),
    (b"minute", 7.7379e+12, 60.0),
    (b"hour", 1.2897e+11, 3600.0),
    (b"day", 5373485.0, 86400.0),
    (b"month", 176546.0, 2592000.0),
    (b"year", 14713.0, 31536000.0),
];

/// SQLite's autoAdjustDate: a raw number as a Julian day number or unix time, by its size.
fn auto_adjust_date(p: &mut DateTime) {
    if !p.raw_s || p.valid_jd {
        p.raw_s = false;
    } else if p.s >= (-21_086_676i64 * 10_000) as f64 && p.s <= (25_340_230i64 * 10_000 + 799) as f64 {
        let r = p.s * 1000.0 + 210_866_760_000_000.0;
        clear_ymd_hms_tz(p);
        p.i_jd = (r + 0.5) as i64;
        p.valid_jd = true;
        p.raw_s = false;
    }
}

/// Months from p.mo brought into 1 to 12, the years carried into p.y.
fn normalize_month(p: &mut DateTime) {
    let x = if p.mo > 0 { (p.mo - 1) / 12 } else { (p.mo - 12) / 12 };
    p.y += x;
    p.mo -= x * 12;
}

/// SQLite's parseModifier: Ok(true) when the modifier is not one (the result is NULL).
fn parse_modifier(z: &[u8], p: &mut DateTime, idx: usize) -> Result<bool> {
    let mut rc = true;
    match at(z, 0).to_ascii_lowercase() {
        b'a' => {
            if z.eq_ignore_ascii_case(b"auto") {
                if idx > 1 {
                    return Ok(true);
                }
                auto_adjust_date(p);
                rc = false;
            }
        }
        b'c' => {
            if z.eq_ignore_ascii_case(b"ceiling") {
                compute_jd(p);
                clear_ymd_hms_tz(p);
                rc = false;
                p.n_floor = 0;
            }
        }
        b'e' => {
            if z.len() < 7 || !z[..7].eq_ignore_ascii_case(b"end of ") {
                return Ok(true);
            }
            if !p.valid_jd && !p.valid_ymd && !p.valid_hms {
                return Ok(true);
            }
            let w = &z[7..];
            compute_ymd(p);
            p.valid_hms = true;
            p.h = 23;
            p.mi = 59;
            p.s = 59.999;
            p.raw_s = false;
            p.tz = 0;
            p.valid_jd = false;
            if w.eq_ignore_ascii_case(b"month") {
                p.d = 1;
                p.mo += 1;
                if p.mo > 12 {
                    p.y += 1;
                    p.mo = 1;
                }
                compute_floor(p);
                compute_jd(p);
                p.i_jd -= i64::from(p.n_floor + 1) * 86_400_000;
                clear_ymd_hms_tz(p);
                rc = false;
            } else if w.eq_ignore_ascii_case(b"year") {
                p.mo = 12;
                p.d = 31;
                rc = false;
            } else if w.eq_ignore_ascii_case(b"day") {
                rc = false;
            }
        }
        b'f' => {
            if z.eq_ignore_ascii_case(b"floor") {
                compute_jd(p);
                p.i_jd -= i64::from(p.n_floor) * 86_400_000;
                clear_ymd_hms_tz(p);
                rc = false;
            }
        }
        b'j' => {
            if z.eq_ignore_ascii_case(b"julianday") {
                if idx > 1 {
                    return Ok(true);
                }
                if p.valid_jd && p.raw_s {
                    rc = false;
                    p.raw_s = false;
                }
            }
        }
        b'l' => {
            if z.eq_ignore_ascii_case(b"localtime") {
                if !p.is_local {
                    to_localtime(p)?;
                }
                rc = false;
                p.is_utc = false;
                p.is_local = true;
            }
        }
        b'u' => {
            if z.eq_ignore_ascii_case(b"unixepoch") && p.raw_s {
                if idx > 1 {
                    return Ok(true);
                }
                let r = p.s * 1000.0 + 210_866_760_000_000.0;
                if (0.0..464_269_060_800_000.0).contains(&r) {
                    clear_ymd_hms_tz(p);
                    p.i_jd = (r + 0.5) as i64;
                    p.valid_jd = true;
                    p.raw_s = false;
                    rc = false;
                }
            } else if z.eq_ignore_ascii_case(b"utc") {
                if !p.is_utc {
                    // The UTC time whose local time this is: a guess, put right by how far its
                    // local time misses, up to four times.
                    compute_jd(p);
                    let orig = p.i_jd;
                    let mut guess = orig;
                    let mut err = 0;
                    let mut cnt = 0;
                    loop {
                        let mut new = DateTime::default();
                        guess -= err;
                        new.i_jd = guess;
                        new.valid_jd = true;
                        to_localtime(&mut new)?;
                        compute_jd(&mut new);
                        err = new.i_jd - orig;
                        let more = cnt < 3;
                        cnt += 1;
                        if err == 0 || !more {
                            break;
                        }
                    }
                    *p = DateTime { i_jd: guess, valid_jd: true, is_utc: true, ..DateTime::default() };
                }
                rc = false;
            }
        }
        b'w' => {
            if z.len() >= 8 && z[..8].eq_ignore_ascii_case(b"weekday ") {
                if let Some(r) = atof(&z[8..]) {
                    let n = r as i32;
                    let same_as_int = r == 0.0 || (r.to_bits() == f64::from(n).to_bits());
                    if (-6.0..=6.0).contains(&r) && same_as_int {
                        compute_ymd_hms(p);
                        p.tz = 0;
                        p.valid_jd = false;
                        compute_jd(p);
                        let mut day = ((p.i_jd + 129_600_000) / 86_400_000) % 7;
                        let n = i64::from(n.abs());
                        if day != n {
                            if day > n {
                                day -= 7;
                            }
                            p.i_jd += (n - day) * 86_400_000;
                            if z[8..].contains(&b'-') {
                                p.i_jd -= 7 * 86_400_000;
                            }
                        }
                        clear_ymd_hms_tz(p);
                        rc = false;
                    }
                }
            }
        }
        b's' => {
            if z.len() < 9 || !z[..9].eq_ignore_ascii_case(b"start of ") {
                if z.eq_ignore_ascii_case(b"subsec") || z.eq_ignore_ascii_case(b"subsecond") {
                    p.use_subsec = true;
                    rc = false;
                }
                return Ok(rc);
            }
            if !p.valid_jd && !p.valid_ymd && !p.valid_hms {
                return Ok(true);
            }
            let w = &z[9..];
            compute_ymd(p);
            p.valid_hms = true;
            p.h = 0;
            p.mi = 0;
            p.s = 0.0;
            p.raw_s = false;
            p.tz = 0;
            p.valid_jd = false;
            if w.eq_ignore_ascii_case(b"month") {
                p.d = 1;
                rc = false;
            } else if w.eq_ignore_ascii_case(b"year") {
                p.mo = 1;
                p.d = 1;
                rc = false;
            } else if w.eq_ignore_ascii_case(b"day") {
                rc = false;
            }
        }
        b'+' | b'-' | b'0'..=b'9' => return Ok(numeric_modifier(z, p)),
        _ => {}
    }
    Ok(rc)
}

/// The modifiers that start with a sign or a digit: NNN units, (+/-)YYYY-MM-DD[ HH:MM[:SS]],
/// (+/-)HH:MM[:SS[.FFF]]. True when the modifier is not one.
fn numeric_modifier(z: &[u8], p: &mut DateTime) -> bool {
    let z0 = z[0];
    let mut n = 1;
    while at(z, n) != 0 {
        let c = at(z, n);
        if c == b':' || is_space(c) {
            break;
        }
        if c == b'-' {
            let mut y = [0; 1];
            if n == 5 && get_digits(tail(z, 1), b"40f", &mut y) == 1 {
                break;
            }
            if n == 6 && get_digits(tail(z, 1), b"50f", &mut y) == 1 {
                break;
            }
        }
        n += 1;
    }
    let Some(mut r) = atof(&z[..n]) else { return true };
    let mut z2 = 0;
    if at(z, n) == b'-' {
        // (+/-)YYYY-MM-DD adds or takes years, months (0 to 11) and days (0 to 30).
        if z0 != b'+' && z0 != b'-' {
            return true;
        }
        let mut v = [0; 3];
        let mut base = 0;
        if n == 5 {
            if get_digits(tail(z, 1), b"40f-20a-20d", &mut v) != 3 {
                return true;
            }
        } else {
            if get_digits(tail(z, 1), b"50f-20a-20d", &mut v) != 3 {
                return true;
            }
            base = 1;
        }
        let (y, m, mut d) = (v[0], v[1], v[2]);
        if m >= 12 || d >= 31 {
            return true;
        }
        compute_ymd_hms(p);
        p.valid_jd = false;
        if z0 == b'-' {
            p.y -= y;
            p.mo -= m;
            d = -d;
        } else {
            p.y += y;
            p.mo += m;
        }
        normalize_month(p);
        compute_floor(p);
        compute_jd(p);
        p.valid_hms = false;
        p.valid_ymd = false;
        p.i_jd += i64::from(d) * 86_400_000;
        if at(z, base + 11) == 0 {
            return false;
        }
        let mut hm = [0; 2];
        if is_space(at(z, base + 11)) && get_digits(tail(z, base + 12), b"20c:20e", &mut hm) == 2 {
            z2 = base + 12;
            n = 2;
        } else {
            return true;
        }
    }
    if at(z, z2 + n) == b':' {
        // (+/-)HH:MM[:SS[.FFF]] adds or takes that much time.
        if !at(z, z2).is_ascii_digit() {
            z2 += 1;
        }
        let mut tx = DateTime::default();
        if parse_hh_mm_ss(tail(z, z2), &mut tx) {
            return true;
        }
        compute_jd(&mut tx);
        tx.i_jd -= 43_200_000;
        let day = tx.i_jd / 86_400_000;
        tx.i_jd -= day * 86_400_000;
        if z0 == b'-' {
            tx.i_jd = -tx.i_jd;
        }
        compute_jd(p);
        clear_ymd_hms_tz(p);
        p.i_jd = p.i_jd.wrapping_add(tx.i_jd);
        return false;
    }
    // NNN units.
    let mut k = n;
    while is_space(at(z, k)) {
        k += 1;
    }
    let unit = tail(z, k);
    let mut len = unit.len();
    if !(3..=10).contains(&len) {
        return true;
    }
    if unit[len - 1].to_ascii_lowercase() == b's' {
        len -= 1;
    }
    compute_jd(p);
    let rounder = if r < 0.0 { -0.5 } else { 0.5 };
    p.n_floor = 0;
    let mut rc = true;
    for (i, &(name, limit, xform)) in XFORMS.iter().enumerate() {
        let limit = f64::from(limit);
        if name.len() == len && unit[..len].eq_ignore_ascii_case(name) && r > -limit && r < limit {
            if i == 4 {
                compute_ymd_hms(p);
                p.mo += r as i32;
                normalize_month(p);
                compute_floor(p);
                p.valid_jd = false;
                r -= f64::from(r as i32);
            } else if i == 5 {
                compute_ymd_hms(p);
                p.y += r as i32;
                compute_floor(p);
                p.valid_jd = false;
                r -= f64::from(r as i32);
            }
            compute_jd(p);
            p.i_jd = p.i_jd.wrapping_add((r * 1000.0 * f64::from(xform) + rounder) as i64);
            rc = false;
            break;
        }
    }
    clear_ymd_hms_tz(p);
    rc
}

/// An argument as the C string SQLite's sqlite3_value_text gives (cut at a NUL), or None for
/// NULL.
fn arg_bytes(v: &Value) -> Option<Vec<u8>> {
    let mut b = match v {
        Value::Null => return None,
        Value::Blob(b) => b.clone(),
        Value::Text(s) => s.as_bytes().to_vec(),
        v => to_text(v)?.into_bytes(),
    };
    if let Some(i) = b.iter().position(|&c| c == 0) {
        b.truncate(i);
    }
    Some(b)
}

/// SQLite's isDate: the time from the arguments (no arguments: now), or None for NULL.
fn is_date(args: &[Value]) -> Result<Option<DateTime>> {
    let mut p = DateTime::default();
    match args.first() {
        None => set_to_current(&mut p),
        Some(Value::Integer(i)) => set_raw_number(&mut p, *i as f64),
        Some(Value::Real(r)) => set_raw_number(&mut p, *r),
        Some(v) => {
            let Some(z) = arg_bytes(v) else { return Ok(None) };
            if parse_date_or_time(&z, &mut p) {
                return Ok(None);
            }
        }
    }
    for (i, m) in args.iter().enumerate().skip(1) {
        let Some(z) = arg_bytes(m) else { return Ok(None) };
        if parse_modifier(&z, &mut p, i)? {
            return Ok(None);
        }
    }
    compute_jd(&mut p);
    if p.is_error || !valid_julian_day(p.i_jd) {
        return Ok(None);
    }
    if args.len() == 1 && p.valid_ymd && p.d > 28 {
        // A YYYY-MM-DD made normal: 2023-02-31 is 2023-03-03.
        p.valid_ymd = false;
    }
    Ok(Some(p))
}

fn fmt_date(x: &mut DateTime) -> String {
    compute_ymd(x);
    let y = x.y.abs();
    let s = format!("{:04}-{:02}-{:02}", y % 10000, x.mo % 100, x.d % 100);
    if x.y < 0 {
        format!("-{s}")
    } else {
        s
    }
}

fn fmt_time(x: &mut DateTime) -> String {
    compute_hms(x);
    let hm = format!("{:02}:{:02}:", x.h % 100, x.mi % 100);
    if x.use_subsec {
        let s = (1000.0 * x.s + 0.5) as i32;
        format!("{hm}{:02}.{:03}", s / 1000 % 100, s % 1000)
    } else {
        format!("{hm}{:02}", (x.s as i32) % 100)
    }
}

/// SQLite's printf, for a real.
fn printf_real(fmt: &str, r: f64) -> String {
    super::printf::printf(&Value::Text(fmt.into()), &[Value::Real(r)]).unwrap_or_default()
}

/// Days after the most recent January 1 (SQLite's daysAfterJan01).
fn days_after_jan01(x: &DateTime) -> i64 {
    let mut jan01 = *x;
    jan01.valid_jd = false;
    jan01.mo = 1;
    jan01.d = 1;
    compute_jd(&mut jan01);
    (x.i_jd - jan01.i_jd + 43_200_000) / 86_400_000
}

/// 0 = Monday.
fn days_after_monday(x: &DateTime) -> i64 {
    ((x.i_jd + 43_200_000) / 86_400_000) % 7
}

/// 0 = Sunday.
fn days_after_sunday(x: &DateTime) -> i64 {
    ((x.i_jd + 129_600_000) / 86_400_000) % 7
}

/// The Thursday of x's week, with its year/month/day (for %G, %g, %V).
fn iso_thursday(x: &DateTime) -> DateTime {
    let mut y = *x;
    y.i_jd += (3 - days_after_monday(x)) * 86_400_000;
    y.valid_ymd = false;
    compute_ymd(&mut y);
    y
}

/// SQLite's strftimeFunc after isDate: None (NULL) for an unknown conversion.
fn strftime(fmt: &[u8], x: &mut DateTime) -> Option<String> {
    compute_jd(x);
    compute_ymd_hms(x);
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        i += 1;
        if c != b'%' {
            out.push(c);
            continue;
        }
        let cf = at(fmt, i);
        i += 1;
        let piece = match cf {
            b'd' => format!("{:02}", x.d),
            b'e' => format!("{:2}", x.d),
            b'f' => printf_real("%06.3f", x.s.min(59.999)),
            b'F' => format!("{:04}-{:02}-{:02}", x.y, x.mo, x.d),
            b'G' => format!("{:04}", iso_thursday(x).y),
            b'g' => format!("{:02}", iso_thursday(x).y % 100),
            b'H' => format!("{:02}", x.h),
            b'k' => format!("{:2}", x.h),
            b'I' | b'l' => {
                let mut h = x.h;
                if h > 12 {
                    h -= 12;
                }
                if h == 0 {
                    h = 12;
                }
                if cf == b'I' {
                    format!("{h:02}")
                } else {
                    format!("{h:2}")
                }
            }
            b'j' => format!("{:03}", days_after_jan01(x) + 1),
            b'J' => printf_real("%.16g", x.i_jd as f64 / 86_400_000.0),
            b'm' => format!("{:02}", x.mo),
            b'M' => format!("{:02}", x.mi),
            b'p' => (if x.h >= 12 { "PM" } else { "AM" }).into(),
            b'P' => (if x.h >= 12 { "pm" } else { "am" }).into(),
            b'R' => format!("{:02}:{:02}", x.h, x.mi),
            b's' => {
                if x.use_subsec {
                    printf_real("%.3f", (x.i_jd - 210_866_760_000_000) as f64 / 1000.0)
                } else {
                    (x.i_jd / 1000 - 21_086_676 * 10_000).to_string()
                }
            }
            b'S' => format!("{:02}", x.s as i32),
            b'T' => format!("{:02}:{:02}:{:02}", x.h, x.mi, x.s as i32),
            b'u' | b'w' => {
                let d = days_after_sunday(x);
                (if d == 0 && cf == b'u' { 7 } else { d }).to_string()
            }
            b'U' => format!("{:02}", (days_after_jan01(x) - days_after_sunday(x) + 7) / 7),
            b'V' => format!("{:02}", days_after_jan01(&iso_thursday(x)) / 7 + 1),
            b'W' => format!("{:02}", (days_after_jan01(x) - days_after_monday(x) + 7) / 7),
            b'Y' => format!("{:04}", x.y),
            b'%' => "%".into(),
            _ => return None,
        };
        out.extend_from_slice(piece.as_bytes());
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// timediffFunc: the time from B to A as "+YYYY-MM-DD HH:MM:SS.SSS", so that
/// datetime(B, timediff(A, B)) is A.
fn timediff(args: &[Value]) -> Result<Value> {
    let Some(mut d1) = is_date(&args[..1])? else { return Ok(Value::Null) };
    let Some(mut d2) = is_date(&args[1..2])? else { return Ok(Value::Null) };
    compute_ymd_hms(&mut d1);
    compute_ymd_hms(&mut d2);
    let sign;
    let (mut y, mut m);
    let again = |d: &mut DateTime| {
        d.valid_jd = false;
        compute_jd(d);
    };
    if d1.i_jd >= d2.i_jd {
        sign = '+';
        y = d1.y - d2.y;
        if y != 0 {
            d2.y = d1.y;
            again(&mut d2);
        }
        m = d1.mo - d2.mo;
        if m < 0 {
            y -= 1;
            m += 12;
        }
        if m != 0 {
            d2.mo = d1.mo;
            again(&mut d2);
        }
        while d1.i_jd < d2.i_jd {
            m -= 1;
            if m < 0 {
                m = 11;
                y -= 1;
            }
            d2.mo -= 1;
            if d2.mo < 1 {
                d2.mo = 12;
                d2.y -= 1;
            }
            again(&mut d2);
        }
        d1.i_jd -= d2.i_jd;
    } else {
        sign = '-';
        y = d2.y - d1.y;
        if y != 0 {
            d2.y = d1.y;
            again(&mut d2);
        }
        m = d2.mo - d1.mo;
        if m < 0 {
            y -= 1;
            m += 12;
        }
        if m != 0 {
            d2.mo = d1.mo;
            again(&mut d2);
        }
        while d1.i_jd > d2.i_jd {
            m -= 1;
            if m < 0 {
                m = 11;
                y -= 1;
            }
            d2.mo += 1;
            if d2.mo > 12 {
                d2.mo = 1;
                d2.y += 1;
            }
            again(&mut d2);
        }
        d1.i_jd = d2.i_jd - d1.i_jd;
    }
    d1.i_jd += 1_486_995_408 * 100_000;
    clear_ymd_hms_tz(&mut d1);
    compute_ymd_hms(&mut d1);
    Ok(Value::Text(format!("{sign}{:04}-{:02}-{:02} {:02}:{:02}:{}", y, m, d1.d - 1, d1.h, d1.mi, printf_real("%06.3f", d1.s))))
}

pub fn call(name: &str, args: &[Value]) -> Result<Value> {
    if name == "timediff" {
        return timediff(args);
    }
    if name == "strftime" {
        let Some(fmt) = args.first().and_then(arg_bytes) else { return Ok(Value::Null) };
        let Some(mut x) = is_date(&args[1..])? else { return Ok(Value::Null) };
        return Ok(strftime(&fmt, &mut x).map_or(Value::Null, Value::Text));
    }
    // current_date, current_time, current_timestamp: no arguments, so now.
    let args = match name {
        "now" | "curdate" | "curtime" => &[][..],
        _ => args,
    };
    let Some(mut x) = is_date(args)? else { return Ok(Value::Null) };
    Ok(match name {
        "date" | "curdate" => Value::Text(fmt_date(&mut x)),
        "time" | "curtime" => Value::Text(fmt_time(&mut x)),
        "datetime" | "now" => {
            let d = fmt_date(&mut x);
            Value::Text(format!("{d} {}", fmt_time(&mut x)))
        }
        "julianday" => {
            compute_jd(&mut x);
            Value::Real(x.i_jd as f64 / 86_400_000.0)
        }
        "unixepoch" => {
            compute_jd(&mut x);
            if x.use_subsec {
                Value::Real((x.i_jd - 210_866_760_000_000) as f64 / 1000.0)
            } else {
                Value::Integer(x.i_jd / 1000 - 21_086_676 * 10_000)
            }
        }
        _ => Value::Null,
    })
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
        assert_eq!(call("date", &[t("2024-01-31"), t("+1 month"), t("floor")]).unwrap(), t("2024-02-29"));
        assert_eq!(call("strftime", &[]).unwrap(), Value::Null);
    }
}
