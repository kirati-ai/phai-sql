//! MySQL's client/server protocol, the parts phai-sql-server speaks: packets, length-encoded
//! numbers and strings, OK / ERR / EOF, column definitions and rows in text and binary form.
//! Written from the protocol's documentation (dev.mysql.com/doc/dev/mysql-server/latest/
//! PAGE_PROTOCOL.html), never from MySQL's code.

use std::io::{self, Read, Write};

use crate::value::Value;

// Capability flags.
pub(crate) const CLIENT_LONG_PASSWORD: u32 = 1;
pub(crate) const CLIENT_FOUND_ROWS: u32 = 2;
pub(crate) const CLIENT_LONG_FLAG: u32 = 4;
pub(crate) const CLIENT_CONNECT_WITH_DB: u32 = 8;
pub(crate) const CLIENT_PROTOCOL_41: u32 = 0x200;
pub(crate) const CLIENT_SSL: u32 = 0x800;
pub(crate) const CLIENT_TRANSACTIONS: u32 = 0x2000;
pub(crate) const CLIENT_SECURE_CONNECTION: u32 = 0x8000;
pub(crate) const CLIENT_MULTI_STATEMENTS: u32 = 0x1_0000;
pub(crate) const CLIENT_MULTI_RESULTS: u32 = 0x2_0000;
pub(crate) const CLIENT_PS_MULTI_RESULTS: u32 = 0x4_0000;
pub(crate) const CLIENT_PLUGIN_AUTH: u32 = 0x8_0000;
pub(crate) const CLIENT_CONNECT_ATTRS: u32 = 0x10_0000;
pub(crate) const CLIENT_PLUGIN_AUTH_LENENC_CLIENT_DATA: u32 = 0x20_0000;
pub(crate) const CLIENT_DEPRECATE_EOF: u32 = 0x100_0000;

/// What this server offers (and CLIENT_SSL when it has a certificate; no LOCAL INFILE).
pub(crate) const SERVER_CAPS: u32 = CLIENT_LONG_PASSWORD
    | CLIENT_FOUND_ROWS
    | CLIENT_LONG_FLAG
    | CLIENT_CONNECT_WITH_DB
    | CLIENT_PROTOCOL_41
    | CLIENT_TRANSACTIONS
    | CLIENT_SECURE_CONNECTION
    | CLIENT_MULTI_STATEMENTS
    | CLIENT_MULTI_RESULTS
    | CLIENT_PS_MULTI_RESULTS
    | CLIENT_PLUGIN_AUTH
    | CLIENT_CONNECT_ATTRS
    | CLIENT_PLUGIN_AUTH_LENENC_CLIENT_DATA
    | CLIENT_DEPRECATE_EOF;

// Server status flags.
pub(crate) const STATUS_IN_TRANS: u16 = 1;
pub(crate) const STATUS_AUTOCOMMIT: u16 = 2;
pub(crate) const STATUS_MORE_RESULTS: u16 = 8;

// Column types.
pub(crate) const T_TINY: u8 = 1;
pub(crate) const T_SHORT: u8 = 2;
pub(crate) const T_LONG: u8 = 3;
pub(crate) const T_FLOAT: u8 = 4;
pub(crate) const T_DOUBLE: u8 = 5;
pub(crate) const T_NULL: u8 = 6;
pub(crate) const T_TIMESTAMP: u8 = 7;
pub(crate) const T_LONGLONG: u8 = 8;
pub(crate) const T_INT24: u8 = 9;
pub(crate) const T_DATE: u8 = 10;
pub(crate) const T_TIME: u8 = 11;
pub(crate) const T_DATETIME: u8 = 12;
pub(crate) const T_YEAR: u8 = 13;
/// MySQL's DECIMAL, sent as text: a column of numbers some whole and some not (phai-sql keeps a
/// DECIMAL as INTEGER or REAL), as MySQL sends its DECIMAL columns and sums.
pub(crate) const T_NEWDECIMAL: u8 = 246;
pub(crate) const T_BLOB: u8 = 252;
pub(crate) const T_VAR_STRING: u8 = 253;

/// utf8mb4_bin: text is compared byte by byte, as phai-sql compares it (docs/dialect.md, 2).
pub(crate) const UTF8MB4_BIN: u16 = 46;
pub(crate) const BINARY: u16 = 63;

const BINARY_FLAG: u16 = 128;

/// The largest packet a client may send after logging in (MySQL's max_allowed_packet default).
pub(crate) const MAX_PACKET: usize = 64 << 20;
/// Before the password is checked, nothing bigger than this is read.
pub(crate) const MAX_LOGIN_PACKET: usize = 64 << 10;

/// Flush queued outgoing packets once the send buffer reaches 256 KB.
const OUT_FLUSH: usize = 256 << 10;

/// Reads and writes packets, keeping their sequence numbers.
pub(crate) struct Conn<S: Read + Write> {
    pub(crate) io: S,
    pub(crate) seq: u8,
    out: Vec<u8>,
    pub(crate) max: usize,
    /// What was read ahead of the packet being taken (`read_ahead`): `ahead[at..end]`.
    ahead: Vec<u8>,
    at: usize,
    end: usize,
}

impl<S: Read + Write> Conn<S> {
    pub(crate) fn new(io: S) -> Conn<S> {
        Conn { io, seq: 0, out: Vec::with_capacity(1 << 16), max: MAX_LOGIN_PACKET, ahead: Vec::new(), at: 0, end: 0 }
    }

    /// From here on a packet's header and its payload come in one read of the connection, not
    /// two (a command is a small packet, and each read is a call into the system). Only once
    /// logged in: before that the connection may still become TLS, whose first bytes must not be
    /// taken here.
    pub(crate) fn read_ahead(&mut self) {
        self.ahead = vec![0; 16 << 10];
    }

    fn take(&mut self, dst: &mut [u8]) -> io::Result<()> {
        let mut done = 0;
        while done < dst.len() {
            if self.at == self.end {
                if dst.len() - done >= self.ahead.len() {
                    // More than is kept ahead (or nothing is): straight to where it goes.
                    return self.io.read_exact(&mut dst[done..]);
                }
                let n = match self.io.read(&mut self.ahead) {
                    Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                self.at = 0;
                self.end = n;
            }
            let n = (self.end - self.at).min(dst.len() - done);
            dst[done..done + n].copy_from_slice(&self.ahead[self.at..self.at + n]);
            self.at += n;
            done += n;
        }
        Ok(())
    }

    /// Reads one whole payload into `payload` (reusing its allocation across commands).
    pub(crate) fn read_into(&mut self, payload: &mut Vec<u8>) -> io::Result<()> {
        payload.clear();
        loop {
            let mut head = [0u8; 4];
            self.take(&mut head)?;
            let len = usize::from(head[0]) | usize::from(head[1]) << 8 | usize::from(head[2]) << 16;
            self.seq = head[3].wrapping_add(1);
            if payload.len() + len > self.max {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "packet bigger than max_allowed_packet"));
            }
            // Grown as the bytes come, a megabyte at a time, not as the header claims: a header
            // alone (16 MB, 64 MB in four) takes no memory from a client that sends nothing more.
            let at = payload.len();
            let mut got = 0;
            while got < len {
                let step = (len - got).min(1 << 20);
                payload.resize(at + got + step, 0);
                self.take(&mut payload[at + got..at + got + step])?;
                got += step;
            }
            super::stats::add(&super::stats::BYTES_RECEIVED, len as u64 + 4);
            if len < 0xff_ffff {
                return Ok(());
            }
        }
    }

    /// One whole payload (a packet of 16 MB - 1 bytes is followed by more of the same payload).
    pub(crate) fn read(&mut self) -> io::Result<Vec<u8>> {
        let mut payload = Vec::new();
        self.read_into(&mut payload)?;
        Ok(payload)
    }

    /// Queues one payload (split into packets as needed); `flush` sends what is queued.
    pub(crate) fn write(&mut self, payload: &[u8]) -> io::Result<()> {
        let mut rest = payload;
        loop {
            let n = rest.len().min(0xff_ffff);
            self.out.extend_from_slice(&[n as u8, (n >> 8) as u8, (n >> 16) as u8, self.seq]);
            self.out.extend_from_slice(&rest[..n]);
            super::stats::add(&super::stats::BYTES_SENT, n as u64 + 4);
            self.seq = self.seq.wrapping_add(1);
            rest = &rest[n..];
            if self.out.len() >= OUT_FLUSH {
                self.flush()?;
            }
            if n < 0xff_ffff {
                return Ok(());
            }
        }
    }

    /// Encodes one packet payload directly into `self.out` with zero intermediate heap allocation,
    /// falling back to multi-packet framing when the payload reaches `0xff_ffff` bytes.
    #[inline]
    pub(crate) fn write_payload_with(&mut self, build: impl FnOnce(&mut Vec<u8>)) -> io::Result<()> {
        let hdr_at = self.out.len();
        self.out.extend_from_slice(&[0, 0, 0, self.seq]);
        build(&mut self.out);
        let len = self.out.len() - hdr_at - 4;
        if len < 0xff_ffff {
            self.out[hdr_at] = len as u8;
            self.out[hdr_at + 1] = (len >> 8) as u8;
            self.out[hdr_at + 2] = (len >> 16) as u8;
            super::stats::add(&super::stats::BYTES_SENT, len as u64 + 4);
            self.seq = self.seq.wrapping_add(1);
            if self.out.len() >= OUT_FLUSH {
                self.flush()?;
            }
            Ok(())
        } else {
            let big = self.out.split_off(hdr_at);
            self.write(&big[4..])
        }
    }

    #[inline]
    pub(crate) fn write_ok(&mut self, affected: u64, last_id: u64, status: u16, warnings: u16, eof_marker: bool) -> io::Result<()> {
        self.write_payload_with(|p| {
            p.push(if eof_marker { 0xfe } else { 0x00 });
            lenenc_int(p, affected);
            lenenc_int(p, last_id);
            p.extend_from_slice(&status.to_le_bytes());
            p.extend_from_slice(&warnings.to_le_bytes());
        })
    }

    #[inline]
    pub(crate) fn write_eof(&mut self, status: u16, warnings: u16) -> io::Result<()> {
        self.write_payload_with(|p| {
            p.push(0xfe);
            p.extend_from_slice(&warnings.to_le_bytes());
            p.extend_from_slice(&status.to_le_bytes());
        })
    }

    #[inline]
    pub(crate) fn write_col_def(&mut self, d: &ColDef) -> io::Result<()> {
        self.write_payload_with(|p| d.encode_into(p))
    }

    #[inline]
    pub(crate) fn write_text_row(&mut self, vals: &[Value]) -> io::Result<()> {
        self.write_payload_with(|out| {
            for v in vals {
                write_text_val(out, v);
            }
        })
    }

    /// A row of the text protocol whose columns' definitions went before it: a DECIMAL(p,s)
    /// column's numbers with its s digits after the point, as MySQL sends them.
    pub(crate) fn write_text_row_typed(&mut self, vals: &[Value], cols: &[ColDef]) -> io::Result<()> {
        self.write_payload_with(|out| {
            for (i, v) in vals.iter().enumerate() {
                match (cols.get(i), v) {
                    (Some(c), Value::Integer(_) | Value::Real(_)) if c.ty == T_NEWDECIMAL && c.decimals <= 30 => lenenc_str(out, decimal_text(v, c.decimals).as_bytes()),
                    // A whole REAL in an integer column (CEIL of a DECIMAL): as the integer.
                    (Some(c), Value::Real(r)) if c.ty == T_LONGLONG && r.fract() == 0.0 && r.abs() < 9.2e18 => lenenc_str(out, (*r as i64).to_string().as_bytes()),
                    _ => write_text_val(out, v),
                }
            }
        })
    }

    #[inline]
    pub(crate) fn write_binary_row(&mut self, vals: &[Value], cols: &[ColDef]) -> std::result::Result<io::Result<()>, usize> {
        let hdr_at = self.out.len();
        let nb = (vals.len() + 7 + 2) / 8;
        self.out.resize(hdr_at + 4 + 1 + nb, 0);
        self.out[hdr_at + 3] = self.seq;
        let bitmap_base = hdr_at + 5;
        for (i, (v, c)) in vals.iter().zip(cols).enumerate() {
            if matches!(v, Value::Null) {
                let bit = i + 2;
                self.out[bitmap_base + bit / 8] |= 1 << (bit % 8);
                continue;
            }
            match (c.ty, v) {
                (T_LONGLONG, Value::Integer(n)) => self.out.extend_from_slice(&n.to_le_bytes()),
                (T_LONGLONG, Value::Real(r)) if r.fract() == 0.0 && r.abs() < 9.2e18 => self.out.extend_from_slice(&(*r as i64).to_le_bytes()),
                (T_DOUBLE, Value::Real(r)) => self.out.extend_from_slice(&r.to_le_bytes()),
                (T_DOUBLE, Value::Integer(n)) => self.out.extend_from_slice(&(*n as f64).to_le_bytes()),
                (T_BLOB, Value::Blob(b)) => lenenc_str(&mut self.out, b),
                (T_BLOB, v) | (T_VAR_STRING, v) => write_text_val(&mut self.out, v),
                (T_NEWDECIMAL, v @ (Value::Integer(_) | Value::Real(_))) if c.decimals <= 30 => lenenc_str(&mut self.out, decimal_text(v, c.decimals).as_bytes()),
                (T_NEWDECIMAL, v @ (Value::Integer(_) | Value::Real(_))) => write_text_val(&mut self.out, v),
                // Text a DECIMAL expression gave (MySQL sends a DECIMAL as its digits anyway).
                (T_NEWDECIMAL, Value::Text(t)) => lenenc_str(&mut self.out, t.as_bytes()),
                _ => {
                    self.out.truncate(hdr_at);
                    return Err(i);
                }
            }
        }
        let len = self.out.len() - hdr_at - 4;
        if len < 0xff_ffff {
            self.out[hdr_at] = len as u8;
            self.out[hdr_at + 1] = (len >> 8) as u8;
            self.out[hdr_at + 2] = (len >> 16) as u8;
            super::stats::add(&super::stats::BYTES_SENT, len as u64 + 4);
            self.seq = self.seq.wrapping_add(1);
            if self.out.len() >= OUT_FLUSH {
                return Ok(self.flush());
            }
            Ok(Ok(()))
        } else {
            let big = self.out.split_off(hdr_at);
            Ok(self.write(&big[4..]))
        }
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        if !self.out.is_empty() {
            self.io.write_all(&self.out)?;
            self.out.clear();
        }
        self.io.flush()
    }
}

// ---------------------------------------------------------------- encoding

pub(crate) fn lenenc_int(out: &mut Vec<u8>, n: u64) {
    if n < 251 {
        out.push(n as u8);
    } else if n < 1 << 16 {
        out.push(0xfc);
        out.extend_from_slice(&(n as u16).to_le_bytes());
    } else if n < 1 << 24 {
        out.push(0xfd);
        out.extend_from_slice(&(n as u32).to_le_bytes()[..3]);
    } else {
        out.push(0xfe);
        out.extend_from_slice(&n.to_le_bytes());
    }
}

pub(crate) fn lenenc_str(out: &mut Vec<u8>, s: &[u8]) {
    lenenc_int(out, s.len() as u64);
    out.extend_from_slice(s);
}

/// A reader over a payload; every read past the end is an error, never a panic.
pub(crate) struct Reader<'a> {
    pub(crate) b: &'a [u8],
    pub(crate) at: usize,
}

fn short() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "packet too short")
}

impl<'a> Reader<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, at: 0 }
    }

    pub(crate) fn left(&self) -> usize {
        self.b.len() - self.at
    }

    pub(crate) fn bytes(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.left() < n {
            return Err(short());
        }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }

    pub(crate) fn u8(&mut self) -> io::Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub(crate) fn u16(&mut self) -> io::Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub(crate) fn u32(&mut self) -> io::Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn u64(&mut self) -> io::Result<u64> {
        let b = self.bytes(8)?;
        Ok(u64::from_le_bytes(b.try_into().expect("8 bytes")))
    }

    pub(crate) fn lenenc(&mut self) -> io::Result<u64> {
        Ok(match self.u8()? {
            0xfc => u64::from(self.u16()?),
            0xfd => {
                let b = self.bytes(3)?;
                u64::from(b[0]) | u64::from(b[1]) << 8 | u64::from(b[2]) << 16
            }
            0xfe => self.u64()?,
            n => u64::from(n),
        })
    }

    pub(crate) fn lenenc_bytes(&mut self) -> io::Result<&'a [u8]> {
        let n = self.lenenc()?;
        self.bytes(usize::try_from(n).map_err(|_| short())?)
    }

    /// Bytes up to a NUL (the NUL skipped); to the end when there is none.
    pub(crate) fn nul_str(&mut self) -> &'a [u8] {
        let rest = &self.b[self.at..];
        match rest.iter().position(|&c| c == 0) {
            Some(i) => {
                self.at += i + 1;
                &rest[..i]
            }
            None => {
                self.at = self.b.len();
                rest
            }
        }
    }
}

// ---------------------------------------------------------------- packets

#[cfg(test)]
pub(crate) fn ok_packet(affected: u64, last_id: u64, status: u16, warnings: u16, eof_marker: bool) -> Vec<u8> {
    let mut p = vec![if eof_marker { 0xfe } else { 0x00 }];
    lenenc_int(&mut p, affected);
    lenenc_int(&mut p, last_id);
    p.extend_from_slice(&status.to_le_bytes());
    p.extend_from_slice(&warnings.to_le_bytes());
    p
}

pub(crate) fn err_packet(code: u16, state: &str, msg: &str) -> Vec<u8> {
    let mut p = vec![0xff];
    p.extend_from_slice(&code.to_le_bytes());
    p.push(b'#');
    let mut st = [b'H', b'Y', b'0', b'0', b'0'];
    for (d, s) in st.iter_mut().zip(state.bytes()) {
        *d = s;
    }
    p.extend_from_slice(&st);
    p.extend_from_slice(msg.as_bytes());
    p
}

pub(crate) fn eof_packet(status: u16, warnings: u16) -> Vec<u8> {
    let mut p = vec![0xfe];
    p.extend_from_slice(&warnings.to_le_bytes());
    p.extend_from_slice(&status.to_le_bytes());
    p
}

/// A column of a result set: its name, table, type and character set.
#[derive(Clone, Debug)]
pub(crate) struct ColDef {
    pub(crate) schema: String,
    pub(crate) table: String,
    /// The table's and the column's own names, when the column is a table's (else empty and
    /// the name).
    pub(crate) org_table: String,
    pub(crate) org_name: String,
    pub(crate) name: String,
    pub(crate) ty: u8,
    pub(crate) charset: u16,
    pub(crate) length: u32,
    pub(crate) flags: u16,
    pub(crate) decimals: u8,
}

impl ColDef {
    pub(crate) fn new(name: &str, ty: u8) -> ColDef {
        let (charset, length, flags, decimals) = match ty {
            T_LONGLONG => (BINARY, 20, BINARY_FLAG, 0),
            T_DOUBLE => (BINARY, 22, BINARY_FLAG, 31),
            T_NEWDECIMAL => (BINARY, 67, BINARY_FLAG, 31),
            T_BLOB => (BINARY, 4_294_967_295, BINARY_FLAG, 0),
            T_NULL => (BINARY, 0, BINARY_FLAG, 0),
            _ => (UTF8MB4_BIN, 1_020, 0, 31),
        };
        ColDef { schema: String::new(), table: String::new(), org_table: String::new(), org_name: name.to_string(), name: name.to_string(), ty, charset, length, flags, decimals }
    }

    pub(crate) fn encode_into(&self, p: &mut Vec<u8>) {
        lenenc_str(p, b"def");
        lenenc_str(p, self.schema.as_bytes());
        lenenc_str(p, self.table.as_bytes());
        lenenc_str(p, if self.org_table.is_empty() { self.table.as_bytes() } else { self.org_table.as_bytes() });
        lenenc_str(p, self.name.as_bytes());
        lenenc_str(p, self.org_name.as_bytes());
        p.push(0x0c);
        p.extend_from_slice(&self.charset.to_le_bytes());
        p.extend_from_slice(&self.length.to_le_bytes());
        p.push(self.ty);
        p.extend_from_slice(&self.flags.to_le_bytes());
        p.push(self.decimals);
        p.extend_from_slice(&[0, 0]);
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut p = Vec::with_capacity(64);
        self.encode_into(&mut p);
        p
    }
}

#[inline]
fn fmt_i64(n: i64, buf: &mut [u8; 24]) -> &[u8] {
    if n == 0 {
        buf[23] = b'0';
        return &buf[23..24];
    }
    let neg = n < 0;
    let mut u = n.unsigned_abs();
    let mut pos = 24;
    while u > 0 {
        pos -= 1;
        buf[pos] = b'0' + (u % 10) as u8;
        u /= 10;
    }
    if neg {
        pos -= 1;
        buf[pos] = b'-';
    }
    &buf[pos..24]
}

struct StackStr {
    buf: [u8; 64],
    len: usize,
}

impl std::fmt::Write for StackStr {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let b = s.as_bytes();
        if self.len + b.len() > self.buf.len() {
            return Err(std::fmt::Error);
        }
        self.buf[self.len..self.len + b.len()].copy_from_slice(b);
        self.len += b.len();
        Ok(())
    }
}

#[inline]
fn fmt_real_stack<'a>(r: f64, sb: &'a mut StackStr) -> &'a [u8] {
    use std::fmt::Write;
    if r.is_nan() {
        return b"NaN";
    }
    if r.is_infinite() {
        return if r > 0.0 { b"inf" } else { b"-inf" };
    }
    sb.len = 0;
    let a = r.abs();
    if a != 0.0 && !(1e-4..1e15).contains(&a) {
        let _ = write!(sb, "{r:e}");
    } else {
        let _ = write!(sb, "{r}");
    }
    &sb.buf[..sb.len]
}

#[inline]
fn write_text_val(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Null => out.push(0xfb),
        Value::Integer(i) => {
            let mut ibuf = [0u8; 24];
            lenenc_str(out, fmt_i64(*i, &mut ibuf));
        }
        Value::Real(r) => {
            let mut sb = StackStr { buf: [0u8; 64], len: 0 };
            lenenc_str(out, fmt_real_stack(*r, &mut sb));
        }
        Value::Text(t) => lenenc_str(out, t.as_bytes()),
        Value::Blob(b) => lenenc_str(out, b),
    }
}

/// A REAL as MySQL shows a DOUBLE: the shortest digits that read back the same, with an
/// exponent for very large and very small numbers.
pub(crate) fn real_text(r: f64) -> String {
    crate::sql::mysqlfn::double_text(r)
}

/// A number as MySQL sends a DECIMAL with `scale` digits after the point (mysqlfn::decimal_text).
pub(crate) fn decimal_text(v: &Value, scale: u8) -> String {
    crate::sql::mysqlfn::decimal_text(v, scale)
}

/// A value as the text protocol sends it (None: NULL).
#[cfg(test)]
pub(crate) fn text_value(v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::Null => None,
        Value::Integer(i) => Some(i.to_string().into_bytes()),
        Value::Real(r) => Some(real_text(*r).into_bytes()),
        Value::Text(t) => Some(t.as_bytes().to_vec()),
        Value::Blob(b) => Some(b.clone()),
    }
}

#[cfg(test)]
pub(crate) fn text_row(vals: &[Value]) -> Vec<u8> {
    let mut p = Vec::with_capacity(vals.len() * 8);
    for v in vals {
        match text_value(v) {
            None => p.push(0xfb),
            Some(b) => lenenc_str(&mut p, &b),
        }
    }
    p
}

/// A row in the binary protocol, each value in its column's type. A value that doesn't fit its
/// column's type (SQLite lets a column hold any) can't be sent this way: Err names the column.
#[cfg(test)]
pub(crate) fn binary_row(vals: &[Value], cols: &[ColDef]) -> std::result::Result<Vec<u8>, usize> {
    let nb = (vals.len() + 7 + 2) / 8;
    let mut p = vec![0u8; 1 + nb];
    for (i, (v, c)) in vals.iter().zip(cols).enumerate() {
        if matches!(v, Value::Null) {
            let bit = i + 2;
            p[1 + bit / 8] |= 1 << (bit % 8);
            continue;
        }
        match (c.ty, v) {
            (T_LONGLONG, Value::Integer(n)) => p.extend_from_slice(&n.to_le_bytes()),
            (T_LONGLONG, Value::Real(r)) if r.fract() == 0.0 && r.abs() < 9.2e18 => p.extend_from_slice(&(*r as i64).to_le_bytes()),
            (T_DOUBLE, Value::Real(r)) => p.extend_from_slice(&r.to_le_bytes()),
            (T_DOUBLE, Value::Integer(n)) => p.extend_from_slice(&(*n as f64).to_le_bytes()),
            (T_BLOB, Value::Blob(b)) => lenenc_str(&mut p, b),
            (T_BLOB, v) | (T_VAR_STRING, v) => lenenc_str(&mut p, &text_value(v).unwrap_or_default()),
            (T_NEWDECIMAL, v @ (Value::Integer(_) | Value::Real(_))) if c.decimals <= 30 => lenenc_str(&mut p, decimal_text(v, c.decimals).as_bytes()),
            (T_NEWDECIMAL, v @ (Value::Integer(_) | Value::Real(_))) => lenenc_str(&mut p, &text_value(v).unwrap_or_default()),
            (T_NEWDECIMAL, Value::Text(t)) => lenenc_str(&mut p, t.as_bytes()),
            _ => return Err(i),
        }
    }
    Ok(p)
}

/// A parameter of COM_STMT_EXECUTE, in the type the client says, as a phai-sql value.
pub(crate) fn binary_param(r: &mut Reader, ty: u8, unsigned: bool) -> io::Result<Value> {
    let int = |n: i64, u: u64| if unsigned { if u > i64::MAX as u64 { Value::Real(u as f64) } else { Value::Integer(u as i64) } } else { Value::Integer(n) };
    Ok(match ty {
        T_NULL => Value::Null,
        T_TINY => {
            let b = r.u8()?;
            int(i64::from(b as i8), u64::from(b))
        }
        T_SHORT | T_YEAR => {
            let b = r.u16()?;
            int(i64::from(b as i16), u64::from(b))
        }
        T_LONG | T_INT24 => {
            let b = r.u32()?;
            int(i64::from(b as i32), u64::from(b))
        }
        T_LONGLONG => {
            let b = r.u64()?;
            int(b as i64, b)
        }
        T_FLOAT => Value::Real(f64::from(f32::from_le_bytes(r.bytes(4)?.try_into().expect("4 bytes")))),
        T_DOUBLE => Value::Real(f64::from_le_bytes(r.bytes(8)?.try_into().expect("8 bytes"))),
        T_DATE | T_DATETIME | T_TIMESTAMP => {
            let n = r.u8()?;
            let b = r.bytes(usize::from(n))?;
            let get = |i: usize| b.get(i).copied().unwrap_or(0);
            let year = u16::from(get(0)) | u16::from(get(1)) << 8;
            let mut s = format!("{year:04}-{:02}-{:02}", get(2), get(3));
            if ty != T_DATE || n > 4 {
                s.push_str(&format!(" {:02}:{:02}:{:02}", get(4), get(5), get(6)));
            }
            if n >= 11 {
                let us = u32::from_le_bytes([get(7), get(8), get(9), get(10)]);
                if us > 0 {
                    s.push_str(&format!(".{us:06}"));
                }
            }
            Value::Text(s)
        }
        T_TIME => {
            let n = r.u8()?;
            let b = r.bytes(usize::from(n))?;
            let get = |i: usize| b.get(i).copied().unwrap_or(0);
            let days = u32::from_le_bytes([get(1), get(2), get(3), get(4)]);
            // In u64: a client may send any days (4,294,967,295 at most), MySQL's own TIME ends at 34.
            let h = u64::from(days) * 24 + u64::from(get(5));
            let mut s = format!("{}{:02}:{:02}:{:02}", if get(0) == 1 { "-" } else { "" }, h, get(6), get(7));
            if n >= 12 {
                let us = u32::from_le_bytes([get(8), get(9), get(10), get(11)]);
                if us > 0 {
                    s.push_str(&format!(".{us:06}"));
                }
            }
            Value::Text(s)
        }
        249..=252 => Value::Blob(r.lenenc_bytes()?.to_vec()),
        _ => {
            let b = r.lenenc_bytes()?;
            match std::str::from_utf8(b) {
                Ok(s) => Value::Text(s.to_string()),
                Err(_) => Value::Blob(b.to_vec()),
            }
        }
    })
}

/// Decodes a parameter of `COM_STMT_EXECUTE` into `slot`, reusing any existing `String` or
/// `Vec<u8>` allocation held by `slot`.
#[inline]
pub(crate) fn binary_param_into(r: &mut Reader, ty: u8, unsigned: bool, slot: &mut Value) -> io::Result<()> {
    match ty {
        249..=252 => {
            let b = r.lenenc_bytes()?;
            if let Value::Blob(dst) = slot {
                dst.clear();
                dst.extend_from_slice(b);
            } else {
                *slot = Value::Blob(b.to_vec());
            }
            Ok(())
        }
        T_NULL | T_TINY | T_SHORT | T_YEAR | T_LONG | T_INT24 | T_LONGLONG | T_FLOAT | T_DOUBLE | T_DATE | T_DATETIME | T_TIMESTAMP | T_TIME => {
            *slot = binary_param(r, ty, unsigned)?;
            Ok(())
        }
        _ => {
            let b = r.lenenc_bytes()?;
            match std::str::from_utf8(b) {
                Ok(s) => {
                    if let Value::Text(dst) = slot {
                        dst.clear();
                        dst.push_str(s);
                    } else {
                        *slot = Value::Text(s.to_string());
                    }
                }
                Err(_) => {
                    if let Value::Blob(dst) = slot {
                        dst.clear();
                        dst.extend_from_slice(b);
                    } else {
                        *slot = Value::Blob(b.to_vec());
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {

    /// A TIME parameter of any number of days (found by tests/server_cert.rs's fuzz: days * 24
    /// overflowed and panicked).
    #[test]
    fn a_time_of_any_days() {
        let mut p = vec![12, 1];
        p.extend_from_slice(&u32::MAX.to_le_bytes());
        p.extend_from_slice(&[23, 59, 59, 0, 0, 0, 0]);
        let v = binary_param(&mut Reader::new(&p), T_TIME, false).unwrap();
        assert_eq!(v, Value::Text("-103079215103:59:59".into()));
    }

    /// A header that claims more than comes: the payload grows with what arrives, so a client
    /// announcing 16 MB and sending ten bytes costs a megabyte at most, never the 16.
    #[test]
    fn a_header_alone_takes_no_memory() {
        struct Io(std::io::Cursor<Vec<u8>>);
        impl Read for Io {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.0.read(b)
            }
        }
        impl Write for Io {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut sent = vec![0xff, 0xff, 0xfe, 0];
        sent.extend_from_slice(&[7; 10]);
        let mut c = Conn::new(Io(std::io::Cursor::new(sent)));
        c.max = MAX_PACKET;
        let mut p = Vec::new();
        assert!(c.read_into(&mut p).is_err());
        assert!(p.capacity() <= 2 << 20, "took {} bytes for a header", p.capacity());
        // Over the cap: refused before anything is taken.
        let mut c = Conn::new(Io(std::io::Cursor::new(vec![0x01, 0x00, 0x01, 0])));
        let mut p = Vec::new();
        assert_eq!(c.read_into(&mut p).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(p.capacity(), 0);
        // What fits arrives whole.
        let mut c = Conn::new(Io(std::io::Cursor::new(vec![3, 0, 0, 0, b'a', b'b', b'c'])));
        assert_eq!(c.read().unwrap(), b"abc");
    }

    /// Each as MySQL 8.0.27 stores and sends the value in a DECIMAL of that scale (2026-12-06).
    #[test]
    fn decimals_as_mysql_sends_them() {
        let cases: &[(Value, u8, &str)] = &[
            (Value::Integer(30), 5, "30.00000"),
            (Value::Real(5.5), 5, "5.50000"),
            (Value::Integer(10), 2, "10.00"),
            (Value::Real(-0.001), 2, "0.00"),
            (Value::Real(0.125), 2, "0.13"),
            (Value::Real(-0.125), 2, "-0.13"),
            (Value::Integer(-3), 0, "-3"),
            (Value::Real(2.675), 2, "2.68"),
            (Value::Real(9.995), 2, "10.00"),
            (Value::Real(-9.5), 0, "-10"),
            (Value::Real(0.1 + 0.2), 5, "0.30000"),
            (Value::Real(1e20), 2, "100000000000000000000.00"),
            (Value::Real(1e-7), 3, "0.000"),
            (Value::Text("x".into()), 2, "x"),
        ];
        for (v, s, want) in cases {
            assert_eq!(decimal_text(v, *s), *want, "{v:?} scale {s}");
        }
    }
    use super::*;

    #[test]
    fn lenenc_round_trip() {
        for n in [0u64, 250, 251, 65535, 65536, (1 << 24) - 1, 1 << 24, u64::MAX] {
            let mut b = Vec::new();
            lenenc_int(&mut b, n);
            assert_eq!(Reader::new(&b).lenenc().unwrap(), n);
        }
    }

    #[test]
    fn reals_as_mysql_shows_them() {
        assert_eq!(real_text(1.0), "1");
        assert_eq!(real_text(0.1), "0.1");
        assert_eq!(real_text(3.5), "3.5");
        assert_eq!(real_text(1e20), "1e20");
        assert_eq!(real_text(-2.5e-7), "-2.5e-7");
    }

    #[test]
    fn a_short_packet_is_an_error() {
        let mut r = Reader::new(&[0xfc, 1]);
        assert!(r.lenenc().is_err());
        let mut r = Reader::new(&[5, 1, 2]);
        assert!(r.lenenc_bytes().is_err());
    }

    #[test]
    fn zero_alloc_packets_match_reference_bytes() {
        let vals = vec![
            Value::Null,
            Value::Integer(0),
            Value::Integer(-1),
            Value::Integer(i64::MIN),
            Value::Integer(i64::MAX),
            Value::Real(0.0),
            Value::Real(-0.0),
            Value::Real(3.141592653589793),
            Value::Real(1e20),
            Value::Real(-2.5e-7),
            Value::Real(f64::NAN),
            Value::Real(f64::INFINITY),
            Value::Real(f64::NEG_INFINITY),
            Value::Text(String::new()),
            Value::Text("ข้าวหอมมะลิ 100%".into()),
            Value::Text("x".repeat(300)),
            Value::Blob(vec![0, 1, 2, 255]),
        ];
        let mut c1 = Conn::new(std::io::Cursor::new(Vec::<u8>::new()));
        c1.write(&text_row(&vals)).unwrap();
        c1.flush().unwrap();

        let mut c2 = Conn::new(std::io::Cursor::new(Vec::<u8>::new()));
        c2.write_text_row(&vals).unwrap();
        c2.flush().unwrap();
        assert_eq!(c1.io.into_inner(), c2.io.into_inner());

        let cols = vec![
            ColDef::new("a", T_LONGLONG),
            ColDef::new("b", T_LONGLONG),
            ColDef::new("c", T_DOUBLE),
            ColDef::new("d", T_VAR_STRING),
            ColDef::new("e", T_BLOB),
        ];
        let bvals = vec![
            Value::Null,
            Value::Integer(-9876543210),
            Value::Real(42.5),
            Value::Text("สวัสดี".into()),
            Value::Blob(vec![9, 8, 7]),
        ];
        let mut b1 = Conn::new(std::io::Cursor::new(Vec::<u8>::new()));
        b1.write(&binary_row(&bvals, &cols).unwrap()).unwrap();
        b1.write(&ok_packet(1234, 5678, STATUS_AUTOCOMMIT, 0, false)).unwrap();
        b1.write(&eof_packet(STATUS_AUTOCOMMIT, 2)).unwrap();
        b1.write(&cols[3].encode()).unwrap();
        b1.flush().unwrap();

        let mut b2 = Conn::new(std::io::Cursor::new(Vec::<u8>::new()));
        b2.write_binary_row(&bvals, &cols).unwrap().unwrap();
        b2.write_ok(1234, 5678, STATUS_AUTOCOMMIT, 0, false).unwrap();
        b2.write_eof(STATUS_AUTOCOMMIT, 2).unwrap();
        b2.write_col_def(&cols[3]).unwrap();
        b2.flush().unwrap();
        assert_eq!(b1.io.into_inner(), b2.io.into_inner());
    }
}
