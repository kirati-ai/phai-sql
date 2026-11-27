//! SQLite's variable-length integers: 1 to 9 bytes, big-endian. The first eight bytes give 7 bits
//! each, with the high bit set when another byte follows; a ninth byte gives all 8 bits.

/// The value and how many bytes it took, or None if `buf` ends first.
pub fn read(buf: &[u8]) -> Option<(u64, usize)> {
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

/// `v` written as a varint (the shortest form). Stage 1 only reads; the writer and the tests use
/// this.
pub fn write(v: u64) -> Vec<u8> {
    if v > 0x00ff_ffff_ffff_ffff {
        // Nine bytes: eight of 7 bits, then the low 8 bits whole.
        let mut out = vec![0u8; 9];
        out[8] = v as u8;
        let mut rest = v >> 8;
        for i in (0..8).rev() {
            out[i] = (rest as u8 & 0x7f) | 0x80;
            rest >>= 7;
        }
        return out;
    }
    let mut groups = vec![(v & 0x7f) as u8];
    let mut rest = v >> 7;
    while rest > 0 {
        groups.push((rest & 0x7f) as u8 | 0x80);
        rest >>= 7;
    }
    groups.reverse();
    groups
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
