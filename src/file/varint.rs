//! SQLite's variable-length integers: 1 to 9 bytes, big-endian. The first eight bytes give 7 bits
//! each, with the high bit set when another byte follows; a ninth byte gives all 8 bits.

/// The value and how many bytes it took, or None if `buf` ends first. 1- to 4-byte varints
/// (rowids up to 268,435,455, serial types, payload sizes) are handled inline without a loop or call.
#[inline]
pub fn read(buf: &[u8]) -> Option<(u64, usize)> {
    match buf {
        &[a, ..] if a < 0x80 => Some((u64::from(a), 1)),
        &[a, b, ..] if b < 0x80 => Some((((u64::from(a & 0x7f)) << 7) | u64::from(b), 2)),
        &[a, b, c, ..] if c < 0x80 => Some((((u64::from(a & 0x7f)) << 14) | ((u64::from(b & 0x7f)) << 7) | u64::from(c), 3)),
        &[a, b, c, d, ..] if d < 0x80 => Some((((u64::from(a & 0x7f)) << 21) | ((u64::from(b & 0x7f)) << 14) | ((u64::from(c & 0x7f)) << 7) | u64::from(d), 4)),
        _ => read_long(buf),
    }
}

#[inline(never)]
fn read_long(buf: &[u8]) -> Option<(u64, usize)> {
    let mut v: u64 = 0;
    for i in 0..8 {
        let b = *buf.get(i)?;
        v = (v << 7) | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    let b = *buf.get(8)?;
    Some(((v << 8) | u64::from(b), 9))
}

/// How many bytes `v` takes as a varint.
#[inline]
pub fn len(v: u64) -> usize {
    if v > 0x00ff_ffff_ffff_ffff {
        9
    } else {
        ((64 - v.leading_zeros() as usize).max(1) + 6) / 7
    }
}

/// Appends `v` as a varint (the shortest form), with no allocation of its own.
#[inline]
pub fn push(out: &mut Vec<u8>, v: u64) {
    if v < 0x80 {
        out.push(v as u8);
        return;
    }
    if v < 0x4000 {
        out.extend_from_slice(&[((v >> 7) as u8) | 0x80, (v as u8) & 0x7f]);
        return;
    }
    if v < 0x20_0000 {
        out.extend_from_slice(&[((v >> 14) as u8) | 0x80, (((v >> 7) as u8) & 0x7f) | 0x80, (v as u8) & 0x7f]);
        return;
    }
    if v < 0x1000_0000 {
        out.extend_from_slice(&[
            ((v >> 21) as u8) | 0x80,
            (((v >> 14) as u8) & 0x7f) | 0x80,
            (((v >> 7) as u8) & 0x7f) | 0x80,
            (v as u8) & 0x7f,
        ]);
        return;
    }
    push_long(out, v);
}

#[inline(never)]
fn push_long(out: &mut Vec<u8>, v: u64) {
    let mut b = [0u8; 9];
    let n = len(v);
    if n == 9 {
        // Nine bytes: eight of 7 bits, then the low 8 bits whole.
        b[8] = v as u8;
        let mut rest = v >> 8;
        for i in (0..8).rev() {
            b[i] = (rest as u8 & 0x7f) | 0x80;
            rest >>= 7;
        }
    } else {
        let mut rest = v;
        for i in (0..n).rev() {
            b[i] = (rest as u8 & 0x7f) | if i + 1 == n { 0 } else { 0x80 };
            rest >>= 7;
        }
    }
    out.extend_from_slice(&b[..n]);
}

/// `v` written as a varint (the shortest form).
pub fn write(v: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(9);
    push(&mut out, v);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_at_every_length() {
        let samples = [
            0u64,
            1,
            127,
            128,
            240,
            2287,
            16383,
            16384,
            (1 << 21) - 1,
            1 << 21,
            (1 << 28) - 1,
            1 << 35,
            (1 << 42) + 5,
            (1 << 49) - 1,
            (1 << 56) - 1,
            1 << 56,
            u64::MAX / 3,
            i64::MAX as u64,
            u64::MAX,
        ];
        for v in samples {
            let b = write(v);
            assert!(b.len() <= 9, "{v}");
            assert_eq!(read(&b), Some((v, b.len())), "{v} as {b:02x?}");
        }
    }

    #[test]
    fn known_bytes() {
        assert_eq!(read(&[0x00]), Some((0, 1)));
        assert_eq!(read(&[0x7f]), Some((127, 1)));
        assert_eq!(read(&[0x81, 0x00]), Some((128, 2)));
        assert_eq!(read(&[0xff; 9]), Some((u64::MAX, 9)));
        // -1 as a rowid.
        assert_eq!(read(&[0xff; 9]).map(|(v, _)| v as i64), Some(-1));
    }

    #[test]
    fn cut_short_is_none() {
        assert_eq!(read(&[]), None);
        assert_eq!(read(&[0x81]), None);
        assert_eq!(read(&[0xff; 8]), None);
    }
}
