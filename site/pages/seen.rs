//! GET /seen: one more visitor, once a person does something on the home page (its script asks,
//! a robot that only opens the page never does), once a year for each browser (the cookie `seen`),
//! and never for a crawler, a script or an AI by its User-Agent (site.rs, is_bot). 204, nothing kept
//! of who asked. The PHP took it as a POST from sendBeacon; a page of PHS asks with fetch (a POST
//! would need the form's CSRF token, which a page that only counts has no need of).
use crate::phs_site::prelude::*;

pub fn get(req: &Request, _db: &Db) -> Result<Reply> {
    let mut r = Reply::status(204).with("Cache-Control", "no-store");
    if req.method() == "GET" && req.cookie("seen").is_none() && !is_bot(req) {
        count(0, 1);
        r = r.with("Set-Cookie", "seen=1; Max-Age=31536000; Path=/; SameSite=Lax; Secure; HttpOnly");
    }
    Ok(r)
}
