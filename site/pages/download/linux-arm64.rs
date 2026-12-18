//! GET /download/linux-arm64: counts the download and sends the browser to the Linux aarch64 tar.gz.
use crate::phs_site::prelude::*;

pub fn get(req: &Request, _db: &Db) -> Result<Reply> {
    Ok(download(req, RELEASE.linux_arm64.as_ref()))
}
