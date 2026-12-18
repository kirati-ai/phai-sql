//! GET /download/server: counts the download and sends the browser to the Windows zip.
use crate::phs_site::prelude::*;

pub fn get(req: &Request, _db: &Db) -> Result<Reply> {
    Ok(download(req, Some(&RELEASE.windows)))
}
