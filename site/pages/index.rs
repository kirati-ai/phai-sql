use crate::phs_site::prelude::*;

/// What the home page shows that changes: the counts.
pub struct Page {
    pub counts: Counts,
}

pub fn load(_req: &Request, _db: &Db) -> Result<Page> {
    Ok(Page { counts: counts() })
}
