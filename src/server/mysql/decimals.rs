//! A DECIMAL(p,s) column written into text by CONCAT, CONCAT_WS, GROUP_CONCAT or CAST(... AS
//! CHAR). MySQL writes the column's s digits (`CONCAT(st, amt)` is `O200.00` for a DECIMAL(10,2)
//! of 200); SQLite's `||` writes the number stored (`O200`). So before translation, such a
//! column, named alone as an argument, is put inside `phai_decimal(col, s)` (src/sql/mysqlfn.rs),
//! which writes it as MySQL does ([`concat_decimals`]). SHOW CREATE VIEW takes it off again
//! (showcreate.rs).
//!
//! An expression of DECIMALs (`amt * 2`, `SUM(amt)`) inside them is written as a number
//! (phai_text); the column of a result such an expression makes is sent with its scale
//! (mysql/types.rs).

use super::{close_of, next_solid, punct, word, Tok, K};

/// `scale(qualifier, column)`: the DECIMAL scale of the column the name means in this statement,
/// None when it isn't a DECIMAL (or can't be told).
pub(crate) fn concat_decimals(t: Vec<Tok>, scale: &dyn Fn(Option<&str>, &str) -> Option<u8>) -> Vec<Tok> {
    // The spans to wrap, with their scale: column names, never overlapping.
    let mut spans: Vec<(usize, usize, u8)> = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let x = &t[i];
        let is_call = x.k == K::Word && (x.is("CONCAT") || x.is("CONCAT_WS") || x.is("GROUP_CONCAT") || x.is("CAST"));
        let open = if is_call { next_solid(&t, i + 1).filter(|&o| t[o].k == K::Punct && t[o].t == "(") } else { None };
        let Some(open) = open else {
            i += 1;
            continue;
        };
        let Ok(close) = close_of(&t, open) else { break };
        // CAST(x AS CHAR...): x, when it goes to text.
        let close = if x.is("CAST") {
            let mut d = 0i32;
            let at = (open + 1..close).find(|&k| {
                match (&t[k].k, t[k].t.as_str()) {
                    (K::Punct, "(") => d += 1,
                    (K::Punct, ")") => d -= 1,
                    _ => {}
                }
                d == 0 && t[k].is("AS")
            });
            match at.filter(|&a| next_solid(&t, a + 1).is_some_and(|w| t[w].is("CHAR") || t[w].is("NCHAR"))) {
                Some(a) => a,
                None => {
                    i = open + 1;
                    continue;
                }
            }
        } else {
            close
        };
        // Each argument by its place: split at the call's own commas.
        let mut a = open + 1;
        let mut d = 0i32;
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for k in open + 1..close {
            match (&t[k].k, t[k].t.as_str()) {
                (K::Punct, "(") => d += 1,
                (K::Punct, ")") => d -= 1,
                (K::Punct, ",") if d == 0 => {
                    parts.push((a, k));
                    a = k + 1;
                }
                _ => {}
            }
        }
        parts.push((a, close));
        for (a, b) in parts {
            // GROUP_CONCAT([DISTINCT] x [ORDER BY ...] [SEPARATOR s]): x alone.
            let mut s = next_solid(&t, a).filter(|&s| s < b);
            if let Some(k) = s.filter(|&k| t[k].is("DISTINCT")) {
                s = next_solid(&t, k + 1).filter(|&n| n < b);
            }
            let Some(s) = s else { continue };
            let end = (s..b).find(|&k| t[k].is("ORDER") || t[k].is("SEPARATOR")).unwrap_or(b);
            let solid: Vec<usize> = (s..end).filter(|&k| t[k].k != K::Space).collect();
            let name = |k: usize| matches!(t[k].k, K::Word | K::Name);
            let (q, c) = match solid.as_slice() {
                [c] if name(*c) => (None, *c),
                [q, dot, c] if name(*q) && t[*dot].t == "." && name(*c) => (Some(*q), *c),
                _ => continue,
            };
            let bare = |k: usize| t[k].t.trim_matches(['"', '`']).to_string();
            if let Some(sc) = scale(q.map(bare).as_deref(), &bare(c)) {
                spans.push((solid[0], c + 1, sc));
            }
        }
        i = open + 1;
    }
    if spans.is_empty() {
        return t;
    }
    spans.sort_by_key(|s| s.0);
    let mut out = Vec::with_capacity(t.len() + spans.len() * 5);
    let mut at = 0;
    for (a, b, s) in spans {
        if a < at {
            continue;
        }
        out.extend(t[at..a].iter().cloned());
        out.extend([word("phai_decimal"), punct("(")]);
        out.extend(t[a..b].iter().cloned());
        out.extend([punct(","), Tok { k: K::Num, t: s.to_string() }, punct(")")]);
        at = b;
    }
    out.extend(t[at..].iter().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::super::{join, split, tokens};
    use super::*;

    fn cd(sql: &str) -> String {
        let t = split(tokens(sql).unwrap()).remove(0);
        // amt is DECIMAL(10,2) in ap, qty DECIMAL(15,5) in wo; st is text.
        let scale = |q: Option<&str>, c: &str| match (q, c) {
            (None | Some("ap") | Some("a"), "amt") => Some(2),
            (None | Some("wo"), "qty") => Some(5),
            _ => None,
        };
        join(&concat_decimals(t, &scale))
    }

    #[test]
    fn decimal_columns_in_text() {
        assert_eq!(cd("SELECT CONCAT(st, amt) FROM ap"), "SELECT CONCAT(st, phai_decimal(amt,2)) FROM ap");
        assert_eq!(cd("SELECT CONCAT_WS('-', a.amt, qty, amt * 2) FROM ap a"), "SELECT CONCAT_WS('-', phai_decimal(a.amt,2), phai_decimal(qty,5), amt * 2) FROM ap a");
        assert_eq!(cd("SELECT GROUP_CONCAT(DISTINCT amt ORDER BY amt SEPARATOR ';') FROM ap"), "SELECT GROUP_CONCAT(DISTINCT phai_decimal(amt,2) ORDER BY amt SEPARATOR ';') FROM ap");
        assert_eq!(cd("SELECT CONCAT('x', CONCAT(amt, st))"), "SELECT CONCAT('x', CONCAT(phai_decimal(amt,2), st))");
        assert_eq!(cd("SELECT CAST(amt AS CHAR), CAST(a.amt AS CHAR(10)), CAST(amt AS SIGNED) FROM ap a"), "SELECT CAST(phai_decimal(amt,2) AS CHAR), CAST(phai_decimal(a.amt,2) AS CHAR(10)), CAST(amt AS SIGNED) FROM ap a");
        // Nothing to do: as it was.
        for same in ["SELECT CONCAT(st, 'x')", "SELECT amt FROM ap", "SELECT CONCAT()", "SELECT COUNT(amt)"] {
            assert_eq!(cd(same), same);
        }
    }
}
