//! The record format: a header of serial types, then the values.

use super::header::TextEncoding;
use super::varint;
use crate::error::{corrupt, Result};
use crate::value::Value;

/// How many body bytes a serial type takes.
fn body_len(t: u64) -> Result<usize> {
    let n = match t {
        0 | 8 | 9 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 6,
        6 | 7 => 8,
        10 | 11 => return Err(corrupt(format!("serial type {t} is reserved"))),
        t if t % 2 == 0 => (t - 12) / 2,
        t => (t - 13) / 2,
    };
    usize::try_from(n).map_err(|_| corrupt("a value longer than memory can hold"))
}

/// A big-endian two's-complement integer of 1 to 8 bytes.
#[inline(always)]
fn int(b: &[u8]) -> i64 {
    match b.len() {
        1 => b[0] as i8 as i64,
        2 => i64::from(i16::from_be_bytes([b[0], b[1]])),
        3 => {
            let sign = if b[0] & 0x80 != 0 { -1i64 << 24 } else { 0 };
            sign | (i64::from(b[0]) << 16) | (i64::from(b[1]) << 8) | i64::from(b[2])
        }
        4 => i64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        6 => {
            let sign = if b[0] & 0x80 != 0 { -1i64 << 48 } else { 0 };
            sign | (i64::from(b[0]) << 40)
                | (i64::from(b[1]) << 32)
                | (i64::from(b[2]) << 24)
                | (i64::from(b[3]) << 16)
                | (i64::from(b[4]) << 8)
                | i64::from(b[5])
        }
        8 => i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
        _ => {
            let mut v: i64 = if b.first().is_some_and(|&x| x & 0x80 != 0) { -1 } else { 0 };
            for &x in b {
                v = (v << 8) | i64::from(x);
            }
            v
        }
    }
}

pub(crate) fn text(b: &[u8], enc: TextEncoding) -> String {
    match enc {
        TextEncoding::Utf8 => String::from_utf8_lossy(b).into_owned(),
        TextEncoding::Utf16Le => String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        TextEncoding::Utf16Be => String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
    }
}

/// The smallest serial type for an integer, and how many bytes it takes.
fn int_type(i: i64) -> (u64, usize) {
    if (-128..=127).contains(&i) {
        (1, 1)
    } else if (-32768..=32767).contains(&i) {
        (2, 2)
    } else if (-8_388_608..=8_388_607).contains(&i) {
        (3, 3)
    } else if (-2_147_483_648..=2_147_483_647).contains(&i) {
        (4, 4)
    } else if (-(1i64 << 47)..(1i64 << 47)).contains(&i) {
        (5, 6)
    } else {
        (6, 8)
    }
}

/// Text in the database's encoding.
pub(crate) fn text_bytes(s: &str, enc: TextEncoding) -> Vec<u8> {
    match enc {
        TextEncoding::Utf8 => s.as_bytes().to_vec(),
        TextEncoding::Utf16Le => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        TextEncoding::Utf16Be => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

/// Values as a record. `small_ints`: 0 and 1 may take no bytes (serial types 8 and 9, schema
/// format 4).
pub(crate) fn encode(values: &[Value], enc: TextEncoding, small_ints: bool) -> Vec<u8> {
    encode_with(values.len(), |i| &values[i], enc, small_ints)
}

/// Like `encode`, with the values given by position, so callers needn't gather them into a
/// vector first: two passes over them (sizes, then bytes) into one buffer of the right size.
pub(crate) fn encode_with<'a>(n: usize, get: impl Fn(usize) -> &'a Value, enc: TextEncoding, small_ints: bool) -> Vec<u8> {
    encode_into(n, get, enc, small_ints, None, &|_| false).0
}

/// The integer a whole-number REAL is stored as, when SQLite would store it so: exactly that
/// integer, within 2^51 either way (sqlite3RealSameAsInt). 0.0 and -0.0 both become 0.
pub(crate) fn real_as_int(r: f64) -> Option<i64> {
    if r == 0.0 {
        return Some(0);
    }
    let i = r as i64;
    ((i as f64).to_bits() == r.to_bits() && (-2_251_799_813_685_248..2_251_799_813_685_248).contains(&i)).then_some(i)
}

/// The record already inside a B-tree cell's bytes: the payload's length (and for a table, the
/// rowid) as varints, then the record - one buffer, no copy. Gives the buffer and where the
/// record starts in it. Whether the cell fits its page whole is the caller's to check.
/// encode_with for fields of a table or index: `real_col` says which are in columns of REAL
/// affinity (whole numbers there are stored as integers).
pub(crate) fn encode_fields<'a>(n: usize, get: impl Fn(usize) -> &'a Value, enc: TextEncoding, small_ints: bool, real_col: &dyn Fn(usize) -> bool) -> Vec<u8> {
    encode_into(n, get, enc, small_ints, None, real_col).0
}

/// `real_col`: whether a field is in a column of REAL affinity (whole numbers there are stored
/// as integers).
pub(crate) fn encode_cell<'a>(n: usize, get: impl Fn(usize) -> &'a Value, enc: TextEncoding, small_ints: bool, rowid: Option<i64>, real_col: &dyn Fn(usize) -> bool) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let start = encode_into_buf(n, get, enc, small_ints, Some(rowid), real_col, &mut out);
    (out, start)
}

pub(crate) fn encode_cell_buf<'a>(n: usize, get: impl Fn(usize) -> &'a Value, enc: TextEncoding, small_ints: bool, rowid: Option<i64>, real_col: &dyn Fn(usize) -> bool, out: &mut Vec<u8>) -> usize {
    encode_into_buf(n, get, enc, small_ints, Some(rowid), real_col, out)
}

fn encode_into<'a>(n: usize, get: impl Fn(usize) -> &'a Value, enc: TextEncoding, small_ints: bool, cell: Option<Option<i64>>, real_col: &dyn Fn(usize) -> bool) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let start = encode_into_buf(n, get, enc, small_ints, cell, real_col, &mut out);
    (out, start)
}

fn encode_into_buf<'a>(n: usize, get: impl Fn(usize) -> &'a Value, enc: TextEncoding, small_ints: bool, cell: Option<Option<i64>>, real_col: &dyn Fn(usize) -> bool, out: &mut Vec<u8>) -> usize {
    if n <= 16 && enc == TextEncoding::Utf8 {
        let mut stypes = [0u64; 16];
        let mut rints = [None::<i64>; 16];
        let mut types = 0usize;
        let mut body = 0usize;
        for i in 0..n {
            let v = get(i);
            let (t, b) = match v {
                Value::Null => (0, 0),
                Value::Integer(0) if small_ints => (8, 0),
                Value::Integer(1) if small_ints => (9, 0),
                Value::Integer(x) => int_type(*x),
                Value::Real(r) => {
                    if real_col(i) {
                        if let Some(x) = real_as_int(*r) {
                            rints[i] = Some(x);
                            if small_ints && (x == 0 || x == 1) {
                                (8 + x as u64, 0)
                            } else {
                                int_type(x)
                            }
                        } else {
                            (7, 8)
                        }
                    } else {
                        (7, 8)
                    }
                }
                Value::Text(s) => {
                    let l = s.len();
                    (13 + 2 * l as u64, l)
                }
                Value::Blob(b) => (12 + 2 * b.len() as u64, b.len()),
            };
            stypes[i] = t;
            types += if t < 0x80 { 1 } else { varint::len(t) };
            body += b;
        }
        let size = if types + 1 < 0x80 {
            types + 1
        } else {
            let mut hs = types + 1;
            while varint::len(hs as u64) + types != hs {
                hs = varint::len(hs as u64) + types;
            }
            hs
        };
        let rec_len = size + body;
        out.clear();
        out.reserve(rec_len + 18);
        if let Some(rowid) = cell {
            if rec_len < 0x80 {
                out.push(rec_len as u8);
            } else {
                varint::push(out, rec_len as u64);
            }
            if let Some(r) = rowid {
                let ru = r as u64;
                if ru < 0x80 {
                    out.push(ru as u8);
                } else {
                    varint::push(out, ru);
                }
            }
        }
        let start = out.len();
        if size < 0x80 {
            out.push(size as u8);
        } else {
            varint::push(out, size as u64);
        }
        for &t in &stypes[..n] {
            if t < 0x80 {
                out.push(t as u8);
            } else {
                varint::push(out, t);
            }
        }
        for i in 0..n {
            if let Some(x) = rints[i] {
                if !(small_ints && (x == 0 || x == 1)) {
                    let (_, k) = int_type(x);
                    out.extend_from_slice(&x.to_be_bytes()[8 - k..]);
                }
                continue;
            }
            match get(i) {
                Value::Null => {}
                Value::Integer(0 | 1) if small_ints => {}
                Value::Integer(x) => {
                    let (_, k) = int_type(*x);
                    out.extend_from_slice(&x.to_be_bytes()[8 - k..]);
                }
                Value::Real(r) => out.extend_from_slice(&r.to_bits().to_be_bytes()),
                Value::Text(s) => out.extend_from_slice(s.as_bytes()),
                Value::Blob(b) => out.extend_from_slice(b),
            }
        }
        return start;
    }
    // A whole-number REAL in a column of REAL affinity is stored as the integer, as SQLite does
    // (it reads back as REAL): a smaller record.
    let get = |i: usize| -> std::borrow::Cow<'a, Value> {
        match get(i) {
            Value::Real(r) if real_col(i) => match real_as_int(*r) {
                Some(x) => std::borrow::Cow::Owned(Value::Integer(x)),
                None => std::borrow::Cow::Borrowed(get(i)),
            },
            v => std::borrow::Cow::Borrowed(v),
        }
    };
    let text_len = |s: &str| if enc == TextEncoding::Utf8 { s.len() } else { 2 * s.encode_utf16().count() };
    let serial = |v: &Value| -> (u64, usize) {
        match v {
            Value::Null => (0, 0),
            Value::Integer(0) if small_ints => (8, 0),
            Value::Integer(1) if small_ints => (9, 0),
            Value::Integer(i) => int_type(*i),
            Value::Real(_) => (7, 8),
            Value::Text(s) => {
                let l = text_len(s);
                (13 + 2 * l as u64, l)
            }
            Value::Blob(b) => (12 + 2 * b.len() as u64, b.len()),
        }
    };
    let (mut types, mut body) = (0, 0);
    for i in 0..n {
        let (t, b) = serial(&get(i));
        types += varint::len(t);
        body += b;
    }
    // The header's size counts its own varint.
    let mut size = types + 1;
    while varint::len(size as u64) + types != size {
        size = varint::len(size as u64) + types;
    }
    out.clear();
    out.reserve(size + body + 18);
    if let Some(rowid) = cell {
        varint::push(out, (size + body) as u64);
        if let Some(r) = rowid {
            varint::push(out, r as u64);
        }
    }
    let start = out.len();
    varint::push(out, size as u64);
    for i in 0..n {
        varint::push(out, serial(&get(i)).0);
    }
    for i in 0..n {
        match &*get(i) {
            Value::Null => {}
            Value::Integer(0 | 1) if small_ints => {}
            Value::Integer(x) => {
                let (_, k) = int_type(*x);
                out.extend_from_slice(&x.to_be_bytes()[8 - k..]);
            }
            Value::Real(r) => out.extend_from_slice(&r.to_bits().to_be_bytes()),
            Value::Text(s) if enc == TextEncoding::Utf8 => out.extend_from_slice(s.as_bytes()),
            Value::Text(s) => out.extend_from_slice(&text_bytes(s, enc)),
            Value::Blob(b) => out.extend_from_slice(b),
        }
    }
    start
}

/// What `splice_cell` does with a field of the old record.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Splice {
    /// Copied as it is.
    Copy,
    /// The new value given for it.
    Set,
    /// Copied, unless its serial type is one its column's affinity changes (`fix` then gives the
    /// value to store): `true` for a TEXT column (numbers become text), `false` for an INTEGER /
    /// NUMERIC column (text and REAL may become integers).
    Check { text_col: bool, real_col: bool },
}

/// Outcome of splicing a row's new cell from its old record.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spliced {
    /// Fewer fields than `kinds.len()`: older row before ADD COLUMN.
    Short,
    /// Every byte of the record is identical to `old`.
    Unchanged,
    /// Written into `out`, record starting at `usize`.
    Made(usize),
}

/// Parses a record's field spans `(serial_type, body_start, body_end)` into `fields`.
#[inline]
pub(crate) fn parse_fields(old: &[u8], fields: &mut Vec<(u64, usize, usize)>) -> Result<()> {
    let (size, k) = varint::read(old).ok_or_else(|| corrupt("a record's header is cut short"))?;
    let size = usize::try_from(size).ok().filter(|&s| s >= k && s <= old.len()).ok_or_else(|| corrupt("a record's header size is out of range"))?;
    fields.clear();
    let (mut at, mut body) = (k, size);
    while at < size {
        let b0 = old[at];
        if b0 < 0x80 {
            at += 1;
            let len = match b0 {
                0 | 8 | 9 => 0usize,
                1 => 1,
                2 => 2,
                3 => 3,
                4 => 4,
                5 => 6,
                6 | 7 => 8,
                10 | 11 => return Err(corrupt(format!("serial type {b0} is reserved"))),
                t => usize::from(t - 12) >> 1,
            };
            let end = body + len;
            if end > old.len() {
                return Err(corrupt("a record's values are cut short"));
            }
            fields.push((u64::from(b0), body, end));
            body = end;
            continue;
        }
        let (t, used) = varint::read(&old[at..size]).ok_or_else(|| corrupt("a record's serial types are cut short"))?;
        at += used;
        let end = body.checked_add(body_len(t)?).filter(|&e| e <= old.len()).ok_or_else(|| corrupt("a record's values are cut short"))?;
        fields.push((t, body, end));
        body = end;
    }
    Ok(())
}

/// `splice_cell` when `fields` already holds `old`'s parsed `(serial_type, body_start, body_end)`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn splice_parsed(old: &[u8], kinds: &[Splice], cols: &[Value], fix: impl Fn(usize, Raw) -> Option<Value>, enc: TextEncoding, small_ints: bool, rowid: i64, real_cols: &[bool], fields: &mut [(u64, usize, usize)], out: &mut Vec<u8>) -> Spliced {
    let n = kinds.len();
    if fields.len() < n {
        return Spliced::Short;
    }
    let text_len = |s: &str| if enc == TextEncoding::Utf8 { s.len() } else { 2 * s.encode_utf16().count() };
    let serial = |v: &Value| -> (u64, usize) {
        match v {
            Value::Null => (0, 0),
            Value::Integer(0) if small_ints => (8, 0),
            Value::Integer(1) if small_ints => (9, 0),
            Value::Integer(i) => int_type(*i),
            Value::Real(_) => (7, 8),
            Value::Text(s) => {
                let l = text_len(s);
                (13 + 2 * l as u64, l)
            }
            Value::Blob(b) => (12 + 2 * b.len() as u64, b.len()),
        }
    };
    // Cache `real_as_int` for `Set` REAL columns once per row (up to 16 columns on stack).
    let mut set_int_cache = [None::<i64>; 16];
    for (i, kind) in kinds.iter().enumerate().take(n.min(16)) {
        if *kind == Splice::Set && real_cols.get(i).copied().unwrap_or(false) {
            if let Value::Real(r) = cols[i] {
                set_int_cache[i] = real_as_int(r);
            }
        }
    }
    let stored = |i: usize, v: &Value| -> Option<Value> {
        if i < 16 {
            return set_int_cache[i].map(Value::Integer);
        }
        match v {
            Value::Real(r) if real_cols.get(i).copied().unwrap_or(false) => real_as_int(*r).map(Value::Integer),
            _ => None,
        }
    };
    // Fields whose affinity changes their stored form: rare, kept here when they come.
    let mut fixed: Vec<(usize, Value)> = Vec::new();
    for (i, kind) in kinds.iter().enumerate() {
        if let Splice::Check { text_col, real_col: r } = *kind {
            let t = fields[i].0;
            let differs = if text_col { (1..=7).contains(&t) || t == 8 || t == 9 } else { (t >= 13 && t % 2 == 1) || (t == 7 && !r) };
            if differs {
                let (t, s, e) = fields[i];
                let raw = raw_value(t, &old[s..e]);
                if let Some(v) = fix(i, raw) {
                    let v = match &v {
                        Value::Real(rv) if real_cols.get(i).copied().unwrap_or(false) => real_as_int(*rv).map_or(v, Value::Integer),
                        _ => v,
                    };
                    fixed.push((i, v));
                }
            }
        }
    }
    // Fast path: no column's affinity changed its stored form and the record has `n` fields.
    if fixed.is_empty() && fields.len() == n {
        let mut same_types = true;
        let mut all_same_bytes = true;
        for (i, kind) in kinds.iter().enumerate() {
            if *kind == Splice::Set {
                let v = &cols[i];
                let sv = stored(i, v);
                let vr = sv.as_ref().unwrap_or(v);
                let (nt, _) = serial(vr);
                if nt != fields[i].0 {
                    same_types = false;
                    break;
                }
                if all_same_bytes {
                    let (_, s, e) = fields[i];
                    let old_b = &old[s..e];
                    let eq = match vr {
                        Value::Null => true,
                        Value::Integer(0 | 1) if small_ints => true,
                        Value::Integer(x) => &x.to_be_bytes()[8 - (e - s)..] == old_b,
                        Value::Real(r) => r.to_bits().to_be_bytes().as_slice() == old_b,
                        Value::Text(st) if enc == TextEncoding::Utf8 => st.as_bytes() == old_b,
                        Value::Text(st) => text_bytes(st, enc).as_slice() == old_b,
                        Value::Blob(b) => b.as_slice() == old_b,
                    };
                    if !eq {
                        all_same_bytes = false;
                    }
                }
            }
        }
        if same_types {
            if all_same_bytes {
                return Spliced::Unchanged;
            }
            out.clear();
            out.reserve(old.len() + 18);
            varint::push(out, old.len() as u64);
            varint::push(out, rowid as u64);
            let start = out.len();
            out.extend_from_slice(old);
            for (i, kind) in kinds.iter().enumerate() {
                if *kind == Splice::Set {
                    let (_, s, e) = fields[i];
                    if s == e {
                        continue;
                    }
                    let dst = &mut out[start + s..start + e];
                    let v = &cols[i];
                    let sv = stored(i, v);
                    match sv.as_ref().unwrap_or(v) {
                        Value::Null => {}
                        Value::Integer(0 | 1) if small_ints => {}
                        Value::Integer(x) => dst.copy_from_slice(&x.to_be_bytes()[8 - (e - s)..]),
                        Value::Real(r) => dst.copy_from_slice(&r.to_bits().to_be_bytes()),
                        Value::Text(st) if enc == TextEncoding::Utf8 => dst.copy_from_slice(st.as_bytes()),
                        Value::Text(st) => dst.copy_from_slice(&text_bytes(st, enc)),
                        Value::Blob(b) => dst.copy_from_slice(b),
                    }
                }
            }
            return Spliced::Made(start);
        }
        // Resized fast path (`n <= 16`, common table width): single pass over header & contiguous
        // untouched body slices without `Cow` or `varint::push` per small serial type.
        if n <= 16 {
            let mut types = 0usize;
            let mut bodies = 0usize;
            for i in 0..n {
                let (t, b) = if kinds[i] == Splice::Set {
                    if let Some(iv) = set_int_cache[i] {
                        if small_ints && (iv == 0 || iv == 1) { (8 + iv as u64, 0) } else { int_type(iv) }
                    } else {
                        serial(&cols[i])
                    }
                } else {
                    (fields[i].0, fields[i].2 - fields[i].1)
                };
                fields[i].0 = t;
                types += if t < 0x80 { 1 } else { varint::len(t) };
                bodies += b;
            }
            let hsize = if types + 1 < 0x80 {
                types + 1
            } else {
                let mut hs = types + 1;
                while varint::len(hs as u64) + types != hs {
                    hs = varint::len(hs as u64) + types;
                }
                hs
            };
            let rec_len = hsize + bodies;
            out.clear();
            out.reserve(rec_len + 18);
            varint::push(out, rec_len as u64);
            varint::push(out, rowid as u64);
            let start = out.len();
            if hsize < 0x80 {
                out.push(hsize as u8);
            } else {
                varint::push(out, hsize as u64);
            }
            for field in fields.iter().take(n) {
                let t = field.0;
                if t < 0x80 {
                    out.push(t as u8);
                } else {
                    varint::push(out, t);
                }
            }
            let mut i = 0;
            while i < n {
                if kinds[i] != Splice::Set {
                    let s0 = fields[i].1;
                    let mut e0 = fields[i].2;
                    i += 1;
                    while i < n && kinds[i] != Splice::Set {
                        e0 = fields[i].2;
                        i += 1;
                    }
                    if s0 < e0 {
                        out.extend_from_slice(&old[s0..e0]);
                    }
                } else {
                    if let Some(iv) = set_int_cache[i] {
                        if !(small_ints && (iv == 0 || iv == 1)) {
                            let (_, k) = int_type(iv);
                            out.extend_from_slice(&iv.to_be_bytes()[8 - k..]);
                        }
                    } else {
                        match &cols[i] {
                            Value::Null => {}
                            Value::Integer(0 | 1) if small_ints => {}
                            Value::Integer(x) => {
                                let (_, k) = int_type(*x);
                                out.extend_from_slice(&x.to_be_bytes()[8 - k..]);
                            }
                            Value::Real(r) => out.extend_from_slice(&r.to_bits().to_be_bytes()),
                            Value::Text(s) if enc == TextEncoding::Utf8 => out.extend_from_slice(s.as_bytes()),
                            Value::Text(s) => out.extend_from_slice(&text_bytes(s, enc)),
                            Value::Blob(b) => out.extend_from_slice(b),
                        }
                    }
                    i += 1;
                }
            }
            return Spliced::Made(start);
        }
    }
    let value_of = |i: usize| -> Option<std::borrow::Cow<'_, Value>> {
        match kinds[i] {
            Splice::Set => {
                let v = &cols[i];
                Some(match stored(i, v) {
                    Some(x) => std::borrow::Cow::Owned(x),
                    None => std::borrow::Cow::Borrowed(v),
                })
            }
            Splice::Check { .. } if !fixed.is_empty() => fixed.iter().find(|(j, _)| *j == i).map(|(_, v)| std::borrow::Cow::Borrowed(v)),
            _ => None,
        }
    };
    // The header pass keeps each field's new serial type in `fields` and marks the fields made
    // (`made`, past 128 fields worked out again), so the body pass asks only for those.
    let (mut types, mut bodies) = (0, 0);
    let mut made = 0u128;
    for i in 0..n {
        let (t, b) = match value_of(i) {
            Some(v) => {
                if i < 128 {
                    made |= 1 << i;
                }
                serial(&v)
            }
            None => (fields[i].0, fields[i].2 - fields[i].1),
        };
        if i < 128 {
            fields[i].0 = t;
        }
        types += varint::len(t);
        bodies += b;
    }
    let is_made = |i: usize| i >= 128 || made & (1 << i) != 0;
    let mut hsize = types + 1;
    while varint::len(hsize as u64) + types != hsize {
        hsize = varint::len(hsize as u64) + types;
    }
    out.clear();
    out.reserve(hsize + bodies + 18);
    varint::push(out, (hsize + bodies) as u64);
    varint::push(out, rowid as u64);
    let start = out.len();
    varint::push(out, hsize as u64);
    for i in 0..n {
        if i < 128 {
            varint::push(out, fields[i].0);
        } else {
            varint::push(out, match value_of(i) {
                Some(v) => serial(&v).0,
                None => fields[i].0,
            });
        }
    }
    for i in 0..n {
        if !is_made(i) {
            out.extend_from_slice(&old[fields[i].1..fields[i].2]);
            continue;
        }
        match value_of(i).as_deref() {
            None => out.extend_from_slice(&old[fields[i].1..fields[i].2]),
            Some(Value::Null) => {}
            Some(Value::Integer(0 | 1)) if small_ints => {}
            Some(Value::Integer(x)) => {
                let (_, k) = int_type(*x);
                out.extend_from_slice(&x.to_be_bytes()[8 - k..]);
            }
            Some(Value::Real(r)) => out.extend_from_slice(&r.to_bits().to_be_bytes()),
            Some(Value::Text(s)) if enc == TextEncoding::Utf8 => out.extend_from_slice(s.as_bytes()),
            Some(Value::Text(s)) => out.extend_from_slice(&text_bytes(s, enc)),
            Some(Value::Blob(b)) => out.extend_from_slice(b),
        }
    }
    Spliced::Made(start)
}

#[inline(always)]
pub(crate) fn raw_value(t: u64, b: &[u8]) -> Raw<'_> {
    match t {
        0 => Raw::Null,
        1..=6 => Raw::Int(int(b)),
        7 => Raw::Real(f64::from_bits(u64::from_be_bytes(b.try_into().expect("8 bytes")))),
        8 => Raw::Int(0),
        9 => Raw::Int(1),
        t if t % 2 == 0 => Raw::Blob(b),
        _ => Raw::Text(b),
    }
}

/// The values of one record, in the order they are stored.
pub(crate) fn decode(p: &[u8], enc: TextEncoding) -> Result<Vec<Value>> {
    decode_some(p, enc, None)
}

/// The values of one record; where `wanted` says false, text and blobs are skipped (NULL), which
/// saves building values a query never reads.
pub(crate) fn decode_some(p: &[u8], enc: TextEncoding, wanted: Option<&[bool]>) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let n = decode_each(
        p,
        enc,
        |k, v| {
            if k >= out.len() {
                out.resize(k + 1, Value::Null);
            }
            out[k] = v;
            true
        },
        wanted,
    )?;
    out.resize(n, Value::Null);
    Ok(out)
}

/// A value seen in place in a record, without building it.
#[derive(Clone, Copy)]
pub(crate) enum Raw<'a> {
    Null,
    Int(i64),
    Real(f64),
    Text(&'a [u8]),
    Blob(&'a [u8]),
}

/// A record's values read in place one after another, without collecting them.
pub(crate) struct RawIter<'a> {
    p: &'a [u8],
    at: usize,
    end: usize,
    body: usize,
}

impl<'a> RawIter<'a> {
    pub(crate) fn new(p: &'a [u8]) -> Result<RawIter<'a>> {
        let (size, n) = varint::read(p).ok_or_else(|| corrupt("a record's header is cut short"))?;
        let size = usize::try_from(size).ok().filter(|&s| s >= n && s <= p.len()).ok_or_else(|| corrupt("a record's header size is out of range"))?;
        Ok(RawIter { p, at: n, end: size, body: size })
    }
}

impl<'a> Iterator for RawIter<'a> {
    type Item = Result<Raw<'a>>;

    fn next(&mut self) -> Option<Result<Raw<'a>>> {
        if self.at >= self.end {
            return None;
        }
        let step = || -> Result<(u64, usize, usize)> {
            let (t, used) = varint::read(&self.p[self.at..self.end]).ok_or_else(|| corrupt("a record's serial types are cut short"))?;
            let end = self.body.checked_add(body_len(t)?).filter(|&e| e <= self.p.len()).ok_or_else(|| corrupt("a record's values are cut short"))?;
            Ok((t, used, end))
        };
        let (t, used, end) = match step() {
            Ok(x) => x,
            Err(e) => {
                self.at = self.end;
                return Some(Err(e));
            }
        };
        let b = &self.p[self.body..end];
        self.at += used;
        self.body = end;
        Some(Ok(match t {
            0 => Raw::Null,
            1..=6 => Raw::Int(int(b)),
            7 => Raw::Real(f64::from_bits(u64::from_be_bytes(b.try_into().expect("8 bytes")))),
            8 => Raw::Int(0),
            9 => Raw::Int(1),
            t if t % 2 == 0 => Raw::Blob(b),
            _ => Raw::Text(b),
        }))
    }
}

/// Reads a record's values in place, handing each to `f` (which returns false to stop).
#[inline]
pub(crate) fn each_raw<'a>(p: &'a [u8], mut f: impl FnMut(usize, Raw<'a>) -> bool) -> Result<usize> {
    let b0_hdr = *p.first().ok_or_else(|| corrupt("a record's header is cut short"))?;
    let (size, mut at) = if b0_hdr < 0x80 {
        let s = usize::from(b0_hdr);
        if s < 1 || s > p.len() {
            return Err(corrupt("a record's header size is out of range"));
        }
        (s, 1usize)
    } else {
        let (sz, n) = varint::read(p).ok_or_else(|| corrupt("a record's header is cut short"))?;
        let s = usize::try_from(sz).ok().filter(|&s| s >= n && s <= p.len()).ok_or_else(|| corrupt("a record's header size is out of range"))?;
        (s, n)
    };
    let mut body = size;
    let mut k = 0;
    while at < size {
        let b0 = p[at];
        if b0 < 0x80 {
            at += 1;
            let (v, len) = match b0 {
                0 => (Raw::Null, 0usize),
                1 => {
                    if body + 1 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    (Raw::Int(p[body] as i8 as i64), 1)
                }
                2 => {
                    if body + 2 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    (Raw::Int(i64::from(i16::from_be_bytes([p[body], p[body + 1]]))), 2)
                }
                3 => {
                    if body + 3 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    (Raw::Int(int(&p[body..body + 3])), 3)
                }
                4 => {
                    if body + 4 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    (Raw::Int(i64::from(i32::from_be_bytes([p[body], p[body + 1], p[body + 2], p[body + 3]]))), 4)
                }
                5 => {
                    if body + 6 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    (Raw::Int(int(&p[body..body + 6])), 6)
                }
                6 => {
                    if body + 8 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    (Raw::Int(i64::from_be_bytes([p[body], p[body + 1], p[body + 2], p[body + 3], p[body + 4], p[body + 5], p[body + 6], p[body + 7]])), 8)
                }
                7 => {
                    if body + 8 > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    let bits = u64::from_be_bytes([p[body], p[body + 1], p[body + 2], p[body + 3], p[body + 4], p[body + 5], p[body + 6], p[body + 7]]);
                    (Raw::Real(f64::from_bits(bits)), 8)
                }
                8 => (Raw::Int(0), 0),
                9 => (Raw::Int(1), 0),
                10 | 11 => return Err(corrupt(format!("serial type {b0} is reserved"))),
                t => {
                    let len = usize::from(t - 12) >> 1;
                    let end = body + len;
                    if end > p.len() {
                        return Err(corrupt("a record's values are cut short"));
                    }
                    let slice = &p[body..end];
                    (if t & 1 == 0 { Raw::Blob(slice) } else { Raw::Text(slice) }, len)
                }
            };
            if !f(k, v) {
                return Ok(k + 1);
            }
            body += len;
            k += 1;
            continue;
        }
        let (t, used) = varint::read(&p[at..size]).ok_or_else(|| corrupt("a record's serial types are cut short"))?;
        at += used;
        let end = body.checked_add(body_len(t)?).filter(|&e| e <= p.len()).ok_or_else(|| corrupt("a record's values are cut short"))?;
        let b = &p[body..end];
        let v = match t {
            0 => Raw::Null,
            1..=6 => Raw::Int(int(b)),
            7 => Raw::Real(f64::from_bits(u64::from_be_bytes(b.try_into().expect("8 bytes")))),
            8 => Raw::Int(0),
            9 => Raw::Int(1),
            t if t % 2 == 0 => Raw::Blob(b),
            _ => Raw::Text(b),
        };
        if !f(k, v) {
            return Ok(k + 1);
        }
        body = end;
        k += 1;
    }
    Ok(k)
}

/// Reads a record in one pass, handing each value with its position to `f` (which returns
/// false to stop). Values `wanted` marks false are skipped, not built. Gives how many values the
/// record holds (or how many were read before stopping).
pub(crate) fn decode_each(p: &[u8], enc: TextEncoding, mut f: impl FnMut(usize, Value) -> bool, wanted: Option<&[bool]>) -> Result<usize> {
    let (size, n) = varint::read(p).ok_or_else(|| corrupt("a record's header is cut short"))?;
    let size = usize::try_from(size).ok().filter(|&s| s >= n && s <= p.len()).ok_or_else(|| corrupt("a record's header size is out of range"))?;
    let mut at = n;
    let mut body = size;
    let mut k = 0;
    while at < size {
        let (t, used) = varint::read(&p[at..size]).ok_or_else(|| corrupt("a record's serial types are cut short"))?;
        at += used;
        let end = body.checked_add(body_len(t)?).filter(|&e| e <= p.len()).ok_or_else(|| corrupt("a record's values are cut short"))?;
        if wanted.is_none_or(|w| w.get(k).copied().unwrap_or(true)) {
            let b = &p[body..end];
            let v = match t {
                0 => Value::Null,
                1..=6 => Value::Integer(int(b)),
                7 => Value::Real(f64::from_bits(u64::from_be_bytes(b.try_into().expect("8 bytes")))),
                8 => Value::Integer(0),
                9 => Value::Integer(1),
                t if t % 2 == 0 => Value::Blob(b.to_vec()),
                _ => Value::Text(text(b, enc)),
            };
            if !f(k, v) {
                return Ok(k + 1);
            }
        }
        body = end;
        k += 1;
    }
    Ok(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(types: &[u64], body: &[u8]) -> Vec<u8> {
        let mut head: Vec<u8> = types.iter().flat_map(|&t| varint::write(t)).collect();
        // The header size counts itself; one byte is enough here.
        head.insert(0, (head.len() + 1) as u8);
        [head, body.to_vec()].concat()
    }

    #[test]
    fn every_serial_type() {
        let thai = "อันดา".as_bytes();
        let body = [
            vec![0xff],                                  // 1: -1
            vec![0x80, 0x00],                            // 2: -32768
            vec![0x7f, 0xff, 0xff],                      // 3: 8388607
            vec![0x80, 0, 0, 0],                         // 4: i32::MIN
            vec![0, 0, 0, 0, 0, 0x2a],                   // 5: 42
            i64::MIN.to_be_bytes().to_vec(),             // 6
            1.5f64.to_be_bytes().to_vec(),               // 7
            thai.to_vec(),                               // text
            vec![1, 2, 3],                               // blob
        ]
        .concat();
        let types = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13 + 2 * thai.len() as u64, 12 + 6, 12, 13];
        let v = decode(&record(&types, &body), TextEncoding::Utf8).unwrap();
        assert_eq!(
            v,
            vec![
                Value::Null,
                Value::Integer(-1),
                Value::Integer(-32768),
                Value::Integer(8388607),
                Value::Integer(i32::MIN.into()),
                Value::Integer(42),
                Value::Integer(i64::MIN),
                Value::Real(1.5),
                Value::Integer(0),
                Value::Integer(1),
                Value::Text("อันดา".into()),
                Value::Blob(vec![1, 2, 3]),
                Value::Blob(vec![]),
                Value::Text(String::new()),
            ]
        );
    }

    #[test]
    fn damaged_records_are_errors() {
        // Header longer than the record.
        assert!(decode(&[9, 1], TextEncoding::Utf8).is_err());
        // A value past the end.
        assert!(decode(&record(&[6], &[0, 0]), TextEncoding::Utf8).is_err());
        // Reserved serial types.
        assert!(decode(&record(&[10], &[]), TextEncoding::Utf8).is_err());
        // A huge text length.
        assert!(decode(&[10, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f], TextEncoding::Utf8).is_err());
    }

    #[test]
    fn utf16_text() {
        let le: Vec<u8> = "ก1".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(text(&le, TextEncoding::Utf16Le), "ก1");
        let be: Vec<u8> = "ก1".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        assert_eq!(text(&be, TextEncoding::Utf16Be), "ก1");
    }
}
