//! SQL printf() and format(): SQLite's sqlite3_str_vappendf (printf.c, public domain) as the SQL
//! function drives it, its arguments taken from the call (SQLITE_PRINTF_SQLFUNC). Every
//! conversion it knows there: %d %i %u %x %X %o %p %r %c %s %z %q %Q %w %j %J %f %e %E %g %G %n
//! %%, the flags `-` `+` ` ` `#` `!` `0` `,`, widths and precisions written or taken from an
//! argument (`*`), and `l`/`ll`. %T and %S (SQLite's own, not for SQL) end the text there, as an
//! unknown conversion does.

use super::convert::{to_int, to_real, to_text};
use super::fpconv::fp_decode;
use crate::error::{Error, Result};
use crate::value::Value;

/// SQLITE_LIMIT_LENGTH as SQLite ships it.
const LIMIT: i64 = 1_000_000_000;

fn too_big() -> Error {
    Error::Sql("string or blob too big".into())
}

/// Text as C sees it: up to the first NUL.
fn cstr(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

/// A value as sqlite3_value_text gives it: a blob's own bytes, anything else as text.
fn bytes_of(v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::Null => None,
        Value::Blob(b) => Some(cstr(b).to_vec()),
        v => to_text(v).map(|s| cstr(s.as_bytes()).to_vec()),
    }
}

/// The arguments after the format, taken in turn; past the last, 0, 0.0 or NULL.
struct Args<'a> {
    a: &'a [Value],
    used: usize,
}

impl Args<'_> {
    fn take(&mut self) -> Option<&Value> {
        let v = self.a.get(self.used);
        if v.is_some() {
            self.used += 1;
        }
        v
    }
    fn int(&mut self) -> i64 {
        self.take().and_then(to_int).unwrap_or(0)
    }
    fn double(&mut self) -> f64 {
        self.take().and_then(to_real).unwrap_or(0.0)
    }
    fn text(&mut self) -> Option<Vec<u8>> {
        self.take().and_then(bytes_of)
    }
}

/// SQLite's StrAccum: bytes, failing as it does once SQLITE_LIMIT_LENGTH would be reached.
struct Out(Vec<u8>);

impl Out {
    fn room(&self, n: i64) -> Result<()> {
        if self.0.len() as i64 + n + 1 > LIMIT {
            Err(too_big())
        } else {
            Ok(())
        }
    }
    fn push(&mut self, s: &[u8]) -> Result<()> {
        if !s.is_empty() {
            self.room(s.len() as i64)?;
            self.0.extend_from_slice(s);
        }
        Ok(())
    }
    fn pad(&mut self, n: i64, c: u8) -> Result<()> {
        if n > 0 {
            self.room(n)?;
            self.0.resize(self.0.len() + n as usize, c);
        }
        Ok(())
    }
}

const DIGITS_UPPER: &[u8; 16] = b"0123456789ABCDEF";
const DIGITS_LOWER: &[u8; 16] = b"0123456789abcdef";

#[derive(Clone, Copy, PartialEq)]
enum Fp {
    Float,
    Exp,
    Generic,
}

/// printf(format, args...) as SQLite 3.54.1 writes it. Bytes that aren't UTF-8 (a precision
/// that cuts a character, a blob's bytes) become U+FFFD, as everywhere text is held here.
pub fn printf(format: &Value, args: &[Value]) -> Result<String> {
    let f = bytes_of(format).unwrap_or_default();
    let at = |i: usize| -> u8 { f.get(i).copied().unwrap_or(0) };
    let mut out = Out(Vec::new());
    let mut ar = Args { a: args, used: 0 };
    let mut i = 0usize;
    'fields: loop {
        let mut c = at(i);
        if c == 0 {
            break;
        }
        if c != b'%' {
            let start = i;
            while at(i) != 0 && at(i) != b'%' {
                i += 1;
            }
            out.push(&f[start..i])?;
            if at(i) == 0 {
                break;
            }
        }
        i += 1;
        c = at(i);
        if c == 0 {
            out.push(b"%")?;
            break;
        }
        // The flags, width and precision.
        let (mut left, mut prefix_flag, mut alt, mut alt2, mut zeropad, mut thousand) = (false, 0u8, false, false, false, false);
        let mut width: i64 = 0;
        let mut precision: i64 = -1;
        loop {
            let mut done = false;
            match c {
                b'-' => left = true,
                b'+' => prefix_flag = b'+',
                b' ' => prefix_flag = b' ',
                b'#' => alt = true,
                b'!' => alt2 = true,
                b'0' => zeropad = true,
                b',' => thousand = true,
                b'l' => {
                    i += 1;
                    c = at(i);
                    if c == b'l' {
                        i += 1;
                        c = at(i);
                    }
                    done = true;
                }
                b'1'..=b'9' => {
                    let mut wx = u32::from(c - b'0');
                    loop {
                        i += 1;
                        c = at(i);
                        if !c.is_ascii_digit() {
                            break;
                        }
                        wx = wx.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
                    }
                    width = i64::from(wx & 0x7fff_ffff);
                    if c != b'.' && c != b'l' {
                        done = true;
                    } else {
                        i -= 1;
                    }
                }
                b'*' => {
                    width = i64::from(ar.int() as i32);
                    if width < 0 {
                        left = true;
                        width = if width >= -2147483647 { -width } else { 0 };
                    }
                    let nx = at(i + 1);
                    if nx != b'.' && nx != b'l' {
                        i += 1;
                        c = at(i);
                        done = true;
                    }
                }
                b'.' => {
                    i += 1;
                    c = at(i);
                    if c == b'*' {
                        precision = i64::from(ar.int() as i32);
                        if precision < 0 {
                            precision = if precision >= -2147483647 { -precision } else { -1 };
                        }
                        i += 1;
                        c = at(i);
                    } else {
                        let mut px = 0u32;
                        while c.is_ascii_digit() {
                            px = px.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
                            i += 1;
                            c = at(i);
                        }
                        precision = i64::from(px & 0x7fff_ffff);
                    }
                    if c == b'l' {
                        i -= 1;
                    } else {
                        done = true;
                    }
                }
                _ => done = true,
            }
            if done {
                break;
            }
            i += 1;
            c = at(i);
            if c == 0 {
                break;
            }
        }
        // The field's text, to be padded to the width below (bytes, or characters with `!`).
        let body: Vec<u8>;
        match c {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' | b'r' => {
                let (base, cset, alt_prefix): (u64, &[u8; 16], &[u8]) = match c {
                    b'x' => (16, DIGITS_LOWER, b"0x"),
                    b'X' => (16, DIGITS_UPPER, b"0X"),
                    b'p' => (16, DIGITS_UPPER, b"0x"),
                    b'o' => (8, DIGITS_UPPER, b"0"),
                    _ => (10, DIGITS_UPPER, b""),
                };
                if !matches!(c, b'd' | b'i' | b'u') {
                    thousand = false;
                }
                let v = ar.int();
                let (mut lv, prefix) = if matches!(c, b'd' | b'i' | b'r') {
                    if v < 0 {
                        (v.unsigned_abs(), b'-')
                    } else {
                        (v as u64, prefix_flag)
                    }
                } else {
                    (v as u64, 0)
                };
                if lv == 0 {
                    alt = false;
                }
                let signlen = i64::from(prefix != 0);
                if zeropad && precision < width - signlen {
                    precision = width - signlen;
                }
                if precision >= 70 - 10 - 70 / 3 {
                    let mut n = precision + 10;
                    if thousand {
                        n += precision / 3;
                    }
                    if n > LIMIT {
                        return Err(too_big());
                    }
                }
                // Written backwards, as SQLite does, then turned round.
                let mut b: Vec<u8> = Vec::new();
                if c == b'r' {
                    const ORD: &[u8; 8] = b"thstndrd";
                    let mut x = (lv % 10) as usize;
                    if x >= 4 || (lv / 10) % 10 == 1 {
                        x = 0;
                    }
                    b.push(ORD[x * 2 + 1]);
                    b.push(ORD[x * 2]);
                }
                loop {
                    b.push(cset[(lv % base) as usize]);
                    lv /= base;
                    if lv == 0 {
                        break;
                    }
                }
                if precision > b.len() as i64 {
                    b.resize(precision as usize, b'0');
                }
                if thousand {
                    let mut g = Vec::with_capacity(b.len() * 4 / 3 + 1);
                    for (k, &d) in b.iter().enumerate() {
                        if k > 0 && k % 3 == 0 {
                            g.push(b',');
                        }
                        g.push(d);
                    }
                    b = g;
                }
                if prefix != 0 {
                    b.push(prefix);
                }
                if alt {
                    b.extend(alt_prefix.iter().rev());
                }
                b.reverse();
                body = b;
            }
            b'f' | b'e' | b'E' | b'g' | b'G' => {
                let mut kind = match c {
                    b'f' => Fp::Float,
                    b'e' | b'E' => Fp::Exp,
                    _ => Fp::Generic,
                };
                let echar = if c == b'E' || c == b'G' { b'E' } else { b'e' };
                let real = ar.double();
                if precision < 0 {
                    precision = 6;
                }
                precision = precision.min(100_000_000);
                let iround = match kind {
                    Fp::Float => -precision,
                    Fp::Generic => {
                        if precision == 0 {
                            precision = 1;
                        }
                        precision
                    }
                    Fp::Exp => precision + 1,
                } as i32;
                let s = fp_decode(real, iround, if alt2 { 20 } else { 16 });
                let (mut z, mut idp) = (s.z, s.idp);
                if s.special == 2 {
                    body = if zeropad { b"null".to_vec() } else { b"NaN".to_vec() };
                    finish(&mut out, &body, width, left, false)?;
                    i += 1;
                    continue 'fields;
                } else if s.special == 1 {
                    if zeropad {
                        z = b"9".to_vec();
                        idp = 1000;
                    } else {
                        let b: &[u8] = if s.neg {
                            b"-Inf"
                        } else if prefix_flag == b'+' {
                            b"+Inf"
                        } else if prefix_flag == b' ' {
                            b" Inf"
                        } else {
                            b"Inf"
                        };
                        finish(&mut out, b, width, left, false)?;
                        i += 1;
                        continue 'fields;
                    }
                }
                let prefix = if s.neg {
                    if alt && prefix_flag == 0 && kind == Fp::Float && idp <= iround {
                        0
                    } else {
                        b'-'
                    }
                } else {
                    prefix_flag
                };
                let exp = idp - 1;
                let rtz;
                if kind == Fp::Generic {
                    precision -= 1;
                    rtz = !alt;
                    if exp < -4 || i64::from(exp) > precision {
                        kind = Fp::Exp;
                    } else {
                        precision -= i64::from(exp);
                        kind = Fp::Float;
                    }
                } else {
                    rtz = alt2;
                }
                let mut e2: i64 = if kind == Fp::Exp { 0 } else { i64::from(idp) - 1 };
                let mut need = e2.max(0) + precision + width + 10;
                if thousand && e2 > 0 {
                    need += (e2 + 2) / 3;
                }
                out.room(need)?;
                let dp = precision > 0 || alt || alt2;
                let n = z.len();
                let mut b: Vec<u8> = Vec::new();
                if prefix != 0 {
                    b.push(prefix);
                }
                let mut j = 0usize;
                if e2 < 0 {
                    b.push(b'0');
                } else if thousand {
                    while e2 >= 0 {
                        b.push(if j < n {
                            j += 1;
                            z[j - 1]
                        } else {
                            b'0'
                        });
                        if e2 % 3 == 0 && e2 > 1 {
                            b.push(b',');
                        }
                        e2 -= 1;
                    }
                } else {
                    j = ((e2 + 1) as usize).min(n);
                    b.extend_from_slice(&z[..j]);
                    e2 -= j as i64;
                    if e2 >= 0 {
                        b.resize(b.len() + (e2 + 1) as usize, b'0');
                        e2 = -1;
                    }
                }
                if dp {
                    b.push(b'.');
                }
                if e2 < -1 && precision > 0 {
                    let nn = (-1 - e2).min(precision);
                    b.resize(b.len() + nn as usize, b'0');
                    precision -= nn;
                }
                if precision > 0 {
                    let nn = ((n - j) as i64).min(precision);
                    if nn > 0 {
                        b.extend_from_slice(&z[j..j + nn as usize]);
                        precision -= nn;
                    }
                    if precision > 0 && !rtz {
                        b.resize(b.len() + precision as usize, b'0');
                    }
                }
                if rtz && dp {
                    while b.last() == Some(&b'0') {
                        b.pop();
                    }
                    if b.last() == Some(&b'.') {
                        if alt2 {
                            b.push(b'0');
                        } else {
                            b.pop();
                        }
                    }
                }
                if kind == Fp::Exp {
                    let mut x = idp - 1;
                    b.push(echar);
                    if x < 0 {
                        b.push(b'-');
                        x = -x;
                    } else {
                        b.push(b'+');
                    }
                    if x >= 100 {
                        b.push(b'0' + (x / 100) as u8);
                        x %= 100;
                    }
                    b.push(b'0' + (x / 10) as u8);
                    b.push(b'0' + (x % 10) as u8);
                }
                let length = b.len() as i64;
                if length < width {
                    let npad = (width - length) as usize;
                    if left {
                        b.resize(b.len() + npad, b' ');
                    } else if !zeropad {
                        b.splice(0..0, std::iter::repeat_n(b' ', npad));
                    } else {
                        let adj = usize::from(prefix != 0);
                        b.splice(adj..adj, std::iter::repeat_n(b'0', npad));
                    }
                }
                out.push(&b)?;
                i += 1;
                continue 'fields;
            }
            b'n' => {
                i += 1;
                continue 'fields;
            }
            b'%' => body = b"%".to_vec(),
            b'c' => {
                let buf: Vec<u8> = match ar.text() {
                    Some(t) if !t.is_empty() => {
                        let mut v = vec![t[0]];
                        if t[0] & 0xc0 == 0xc0 {
                            while v.len() < 4 && v.len() < t.len() && t[v.len()] & 0xc0 == 0x80 {
                                v.push(t[v.len()]);
                            }
                        }
                        v
                    }
                    _ => vec![0],
                };
                if precision > 1 {
                    width -= precision - 1;
                    if width > 1 && !left {
                        out.pad(width - 1, b' ')?;
                        width = 0;
                    }
                    let copies = precision - 1;
                    out.room(buf.len() as i64 * copies)?;
                    for _ in 0..copies {
                        out.push(&buf)?;
                    }
                }
                body = buf;
                alt2 = true;
            }
            b's' | b'z' => {
                let t = ar.text().unwrap_or_default();
                let length = if precision >= 0 {
                    if alt2 {
                        let (mut z, mut p) = (0usize, precision);
                        while p > 0 && z < t.len() {
                            p -= 1;
                            let b = t[z];
                            z += 1;
                            if b >= 0xc0 {
                                while z < t.len() && t[z] & 0xc0 == 0x80 {
                                    z += 1;
                                }
                            }
                        }
                        z
                    } else {
                        (precision as usize).min(t.len())
                    }
                } else {
                    t.len()
                };
                body = t[..length].to_vec();
            }
            b'j' | b'J' => {
                let big = c == b'J';
                let start = out.0.len();
                match ar.text() {
                    None => {
                        if big {
                            out.push(b"null")?;
                        }
                    }
                    Some(e) => {
                        if big {
                            out.push(b"\"")?;
                        }
                        let at_e = |k: i64| -> u8 { e.get(k as usize).copied().unwrap_or(0) };
                        let mut px = precision;
                        if px < 0 {
                            px = 0x7fff_ffff;
                        } else if alt2 {
                            let mut k = 0i64;
                            while k < px && at_e(k) != 0 {
                                if at_e(k) & 0xc0 == 0x80 {
                                    px += 1;
                                }
                                k += 1;
                            }
                            if k == px {
                                while at_e(px) & 0xc0 == 0x80 {
                                    px += 1;
                                }
                            }
                        }
                        let (mut k, mut j) = (0i64, 0i64);
                        while k < px {
                            let ch = at_e(k);
                            if ch <= 0x1f || ch == b'"' || ch == b'\\' {
                                if j < k {
                                    out.push(&e[j as usize..k as usize])?;
                                }
                                j = k + 1;
                                if ch == 0 {
                                    break;
                                }
                                out.push(b"\\")?;
                                if ch > 0x1f {
                                    out.push(&[ch])?;
                                } else if (1u32 << ch) & 0x3700 != 0 {
                                    out.push(&[b"btn?fr"[usize::from(ch - 8)]])?;
                                } else {
                                    out.push(b"u00")?;
                                    out.push(&[DIGITS_LOWER[usize::from(ch >> 4)], DIGITS_LOWER[usize::from(ch & 0xf)]])?;
                                }
                            }
                            k += 1;
                        }
                        if j < k {
                            out.push(&e[j as usize..k as usize])?;
                        }
                        if big {
                            out.push(b"\"")?;
                        }
                    }
                }
                if width > 0 {
                    let n = (out.0.len() - start) as i64;
                    let mut len = n;
                    if alt2 && n > 0 {
                        len -= out.0[start..].iter().filter(|&&b| b & 0xc0 == 0x80).count() as i64;
                    }
                    if width > len {
                        let sp = width - len;
                        out.pad(sp, b' ')?;
                        if !left && n > 0 {
                            out.0[start..].rotate_right(sp as usize);
                        }
                    }
                }
                i += 1;
                continue 'fields;
            }
            b'q' | b'Q' | b'w' => {
                let (esc, mut need_quote): (Vec<u8>, u8) = match ar.text() {
                    None => ((if c == b'Q' { "NULL" } else { "(NULL)" }).into(), 0),
                    Some(t) => (t, u8::from(c == b'Q')),
                };
                let q = if c == b'w' {
                    alt = false;
                    b'"'
                } else {
                    b'\''
                };
                // How much of the argument: the precision in bytes (characters with `!`).
                let (mut k, mut m, mut n) = (precision, 0usize, 0i64);
                while k != 0 && m < esc.len() {
                    let ch = esc[m];
                    if ch == q {
                        n += 1;
                    }
                    if alt2 && ch & 0xc0 == 0xc0 {
                        while m + 1 < esc.len() && esc[m + 1] & 0xc0 == 0x80 {
                            m += 1;
                        }
                    }
                    m += 1;
                    k -= 1;
                }
                if alt {
                    // %#q: unistr()-style backslash escapes; %#Q likewise when there is a control
                    // character, in unistr('...').
                    let back = esc[..m].iter().filter(|&&b| b == b'\\').count() as i64;
                    let ctrl = esc[..m].iter().filter(|&&b| b != b'\\' && b <= 0x1f).count() as i64;
                    if ctrl > 0 || c == b'q' {
                        n += back + 5 * ctrl;
                        if c == b'Q' {
                            n += 10;
                            need_quote = 2;
                        }
                    } else {
                        alt = false;
                    }
                }
                n += m as i64 + 3;
                if n > LIMIT {
                    return Err(too_big());
                }
                let mut b: Vec<u8> = Vec::with_capacity(n as usize);
                match need_quote {
                    2 => b.extend_from_slice(b"unistr('"),
                    1 => b.push(b'\''),
                    _ => {}
                }
                for &ch in &esc[..m] {
                    b.push(ch);
                    if ch == q {
                        b.push(ch);
                    } else if alt && ch == b'\\' {
                        b.push(b'\\');
                    } else if alt && ch <= 0x1f {
                        b.pop();
                        b.extend_from_slice(b"\\u00");
                        b.push(if ch >= 0x10 { b'1' } else { b'0' });
                        b.push(DIGITS_LOWER[usize::from(ch & 0xf)]);
                    }
                }
                if need_quote != 0 {
                    b.push(b'\'');
                    if need_quote == 2 {
                        b.push(b')');
                    }
                }
                body = b;
            }
            // %T, %S and anything unknown: SQLite stops there, keeping what it has written.
            _ => break,
        }
        finish(&mut out, &body, width, left, alt2)?;
        i += 1;
    }
    Ok(String::from_utf8(out.0).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

/// The field padded with spaces to `width`: bytes, or characters when `chars` (the `!` flag).
fn finish(out: &mut Out, body: &[u8], width: i64, left: bool, chars: bool) -> Result<()> {
    let mut width = width;
    if chars && width > 0 {
        width += body.iter().filter(|&&b| b & 0xc0 == 0x80).count() as i64;
    }
    width -= body.len() as i64;
    if width > 0 && !left {
        out.pad(width, b' ')?;
    }
    out.push(body)?;
    if width > 0 && left {
        out.pad(width, b' ')?;
    }
    Ok(())
}
