//! GET /learn: the guide's home in the visitor's language (`?lang=en` or the language PHS keeps), as
//! the PHP site's learn/index.html sent everyone to th/index.html.
use crate::phs_site::prelude::*;

pub fn get(req: &Request, _db: &Db) -> Result<Reply> {
    Ok(Reply::redirect(learn_href(req)))
}
