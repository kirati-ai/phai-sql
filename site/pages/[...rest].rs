//! Every address no page and no file of public/ answers. The PHP site's old addresses (its lessons
//! as `/learn/th/X.html`, `/learn/th/index.html`, `/index.php`), which other sites link to
//! (phai-dbstudio's among them), are sent on with 301 to where they are now, the query kept
//! (`/index.php?lang=en` → `/?lang=en`); anything else is phs's own 404 page.
use crate::phs_site::prelude::*;

pub fn get(req: &Request, _db: &Db) -> Result<Reply> {
    let Some(to) = old_address(req.path()) else { return Err(not_found()) };
    let q: Vec<String> = req.queries().iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect();
    let to = if q.is_empty() { to } else { format!("{to}?{}", q.join("&")) };
    Ok(Reply::status(301).with("Location", &to))
}

/// A query's name or value as it goes back into an address.
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
