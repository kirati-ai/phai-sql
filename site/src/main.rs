// phai-sql.monrak.net, a site of ภาษาไผ่ · PHS: its pages are in pages/, phs writes src/phs_site.rs from them.
#![forbid(unsafe_code)]
mod phs_site;

fn main() {
    phs::run(phs_site::SITE);
}
