//! phai-sql.monrak.net: what every page sees. The words and numbers of the home page (lifted from the
//! PHP page it replaces, site/index.php until 2026-12-18), the release on offer (release.rs, written by
//! build.py), and the download and visitor counts kept in the site's data folder.
//!
//! Facts come from docs/facts.md; no other product is named to compare, except in the speed tables
//! the owner asked for by name (2026-12-02).

use phs::prelude::*;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

// the release on offer: written by build.py --release (src/release.rs)
#[path = "release.rs"] // phs-audit: ok ไฟล์ของเว็บนี้เองใน src/ ที่ phs audit ตรวจด้วย
mod release;
pub use release::*;

/// The site's own address, for canonical and the alternates.
pub const BASE: &str = "https://phai-sql.monrak.net/";

/// `3.0` for 3,072,498 bytes: megabytes with one decimal, as the PHP's number_format did.
pub fn mb(size: u64) -> String {
    format!("{:.1}", size as f64 / 1_048_576.0)
}

/// `1,234`
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The guide's home in the page's language.
pub fn learn_href(req: &Request) -> &'static str {
    if req.lang() == "en" { "/learn/en" } else { "/learn/th" }
}

// ---- the counts: storage/counts.json on the PHP site, the data folder's counts.json here ----

/// How many downloads and visitors the site has counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub downloads: u64,
    pub visitors: u64,
}

fn data_dir() -> PathBuf {
    std::env::var_os("PHS_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data"))
}

/// `{"downloads":42,"visitors":103}` as the PHP wrote it (spaces and the keys' order may differ, a
/// key left out is 0). `None` for anything else, so a file someone broke is never written over.
pub fn parse_counts(s: &str) -> Option<Counts> {
    let s = s.trim();
    if !(s.starts_with('{') && s.ends_with('}')) {
        return None;
    }
    let num = |key: &str| -> Option<u64> {
        let Some(at) = s.find(&format!("\"{key}\"")) else { return Some(0) };
        let rest = s[at + key.len() + 2..].trim_start().strip_prefix(':')?.trim_start();
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse().ok()
    };
    Some(Counts { downloads: num("downloads")?, visitors: num("visitors")? })
}

/// The counts now (0 and 0 when there is no file yet or it cannot be read).
pub fn counts() -> Counts {
    std::fs::read_to_string(data_dir().join("counts.json")).ok().and_then(|s| parse_counts(&s)).unwrap_or_default()
}

/// One more download or visitor. Threads of this process wait on a mutex; the old and the new
/// version of the site, both running for a moment while phs serve swaps them, on a lock file. The
/// file is written whole beside and renamed, so a power cut leaves the old counts or the new ones.
pub fn count(downloads: u64, visitors: u64) {
    // phs-audit: ok one lock for the counts file, shared on purpose: it holds no request's data
    static ONE: Mutex<()> = Mutex::new(());
    let _held = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(e) = count_in(&data_dir(), downloads, visitors) {
        eprintln!("phai-sql-website: counts.json: {e}");
    }
}

fn count_in(dir: &std::path::Path, downloads: u64, visitors: u64) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("counts.lock"))?;
    lock.lock()?;
    let file = dir.join("counts.json");
    let now = match std::fs::read_to_string(&file) {
        Ok(s) => match parse_counts(&s) {
            Some(c) => c,
            None => return Err(std::io::Error::other("not the counts as written: left as it is")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Counts::default(),
        Err(e) => return Err(e),
    };
    let next = Counts { downloads: now.downloads.saturating_add(downloads), visitors: now.visitors.saturating_add(visitors) };
    let tmp = dir.join("counts.json.new");
    let mut f = std::fs::File::create(&tmp)?;
    write!(f, "{{\"downloads\":{},\"visitors\":{}}}", next.downloads, next.visitors)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &file)
}

/// The answer of every /download/...: 302 to the file under public/files/, counted as the PHP did (on
/// GET only, so a HEAD or a link checker adds nothing); 404 when the release has no such file.
pub fn download(req: &Request, file: Option<&File>) -> Reply {
    let Some(f) = file else { return Reply::not_found() };
    if req.method() == "GET" {
        count(1, 0);
    }
    Reply::status(302).with("Location", &format!("/files/{}", f.file)).with("Cache-Control", "no-store")
}

/// A crawler, a script or an AI collecting pages: counted as nobody (the PHP's list, word for word).
pub fn is_bot(req: &Request) -> bool {
    let ua = req.header("user-agent").unwrap_or("").to_ascii_lowercase();
    const WORDS: &[&str] = &[
        "bot", "crawl", "spider", "slurp", "curl", "wget", "python", "httpclient", "java/", "go-http", "headless", "preview", "scan",
        "monitor", "fetch", "gptbot", "claude", "perplexity", "bytespider", "facebookexternal", "whatsapp", "telegram", "discord",
        "slack",
    ];
    ua.is_empty() || WORDS.iter().any(|w| ua.contains(w))
}

// ---- the home page's words: (icon, Thai heading, Thai text, English heading, English text) ----

pub type Card = (&'static str, &'static str, &'static str, &'static str, &'static str);

pub const FEAT: [Card; 9] = [
    ("ti-database", "ไฟล์ที่ใครก็เปิดได้", "เก็บข้อมูลเป็นไฟล์ SQLite มาตรฐาน โปรแกรมอื่นเปิดไฟล์ของ Phai SQL ได้ และ Phai SQL เปิดไฟล์ของโปรแกรมอื่นได้",
        "Files anyone can open", "Data kept in standard SQLite files: other programs open Phai SQL's files, and Phai SQL opens theirs"),
    ("ti-code", "SQL ครบ", "JOIN ทุกชนิด, subquery, WITH และ WITH RECURSIVE, window function, UPSERT, RETURNING, view, trigger, JSON และ JSON5, ฟังก์ชันวันที่",
        "Full SQL", "Every kind of JOIN, subqueries, WITH and WITH RECURSIVE, window functions, UPSERT, RETURNING, views, triggers, JSON and JSON5, date functions"),
    ("ti-lock", "เข้ารหัสไฟล์", "AES-256 กับ HMAC-SHA512 รูปแบบเดียวกับ SQLCipher 4 รหัสผ่านแยกรายคน กุญแจกู้คืน เปลี่ยนกุญแจได้",
        "Encrypted files", "AES-256 and HMAC-SHA512 in SQLCipher 4's format; a password for each person, a recovery key, re-keying"),
    ("ti-robot", "ให้ AI ใช้อย่างปลอดภัย", "AI อ่านได้อย่างเดียว คอลัมน์ส่วนตัวถูกบัง (081*****78) และใช้เดาค่าไม่ได้ จำกัดแถวและเวลา บันทึกทุกคำสั่ง",
        "Safe for AI", "An AI only reads; private columns come masked (081*****78) and can't be used to guess; row and time limits; every statement logged"),
    ("ti-vector", "vector สำหรับ AI", "เก็บ embedding ในตารางธรรมดา ค้นข้อความที่ใกล้ความหมายที่สุด พร้อมทางไปสู่ RAG กับ Phai AI",
        "Vectors for AI", "Embeddings in ordinary tables, nearest-meaning search, and the way to RAG with Phai AI"),
    ("ti-language", "ภาษาไทย", "COLLATE THAI เรียงตามพจนานุกรม (สระหน้าเรียงตามพยัญชนะที่ตามมา) คู่มือและข้อความภาษาไทย",
        "Thai", "COLLATE THAI: Thai dictionary order (a leading vowel sorts by the consonant after it); a Thai guide and messages"),
    ("ti-server", "เซิร์ฟเวอร์", "พูดโปรโตคอลแบบ MySQL: phpMyAdmin, PHP (mysqli, PDO), mysql และ mysqldump ใช้ได้ ผู้ใช้และสิทธิ์รายคน TLS",
        "A server", "Speaks MySQL's protocol: phpMyAdmin, PHP (mysqli, PDO), mysql and mysqldump work; users and rights; TLS"),
    ("ti-git-merge", "ใช้ไฟล์เดียวกันพร้อมกัน", "transaction, savepoint, โหมด rollback journal และ WAL อ่านหลายคนพร้อมกัน ใช้ไฟล์ร่วมกับโปรแกรมอื่นได้ด้วย lock แบบเดียวกัน",
        "One file, many users", "Transactions, savepoints, rollback-journal and WAL modes, many readers at once, the file shared with other programs through the same locks"),
    ("ti-brand-rust", "Rust ทั้งหมด", "เขียนจากข้อกำหนด ไม่ได้ห่อโค้ดของใคร cryptography จาก RustCrypto ใช้เป็น library ในโปรแกรม Rust หรือเปิดเป็นเซิร์ฟเวอร์",
        "All Rust", "Written from the specifications, wrapping nobody's code; cryptography from RustCrypto; a library in Rust programs or a server"),
];

/// (icon, Thai date, Thai heading, Thai text, English date, English heading, English text)
pub type News = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

pub const NEWS: [News; 16] = [
    ("ti-certificate", "16 ธ.ค. 2569", "ใบรับรองของเครื่องยนต์และเซิร์ฟเวอร์", "ทุกข้อมีหลักฐานที่รันได้: รูปแบบไฟล์ SQLite, sqllogictest 622 จาก 622, SQLCipher 4, ไฟดับทุกจุดเขียน, fuzz และขีดจำกัดของ SQLite 13 จาก 15 ข้อ ตอบด้วยคำเดียวกับ SQLite เซิร์ฟเวอร์ตรวจกับไคลเอนต์ MySQL จริงและ fuzz ก่อนและหลัง login",
        "16 Dec 2026", "The engine's and the server's certificates", "Runnable evidence for each line: SQLite's file format, sqllogictest 622 of 622, SQLCipher 4, a power cut at every write, fuzzing, and 13 of SQLite's 15 limits answered in its own words. The server checked with real MySQL clients and fuzzed before and after login"),
    ("ti-files", "16 ธ.ค. 2569", "ATTACH DATABASE", "ต่อไฟล์ฐานข้อมูลอื่นได้ 10 ไฟล์ อ่านและเขียนตาราง ดัชนี view และ trigger ของไฟล์ที่ต่อ หนึ่ง transaction เขียนได้ไฟล์เดียว ไฟล์ที่สองถูกปฏิเสธชัดเจน",
        "16 Dec 2026", "ATTACH DATABASE", "Up to 10 other database files; their tables, indexes, views and triggers read and written. One transaction changes one file; a second is refused clearly"),
    ("ti-users", "16 ธ.ค. 2569", "คิวที่เป็นธรรม", "หลายคนเขียนไฟล์เดียวกันในโปรแกรมเดียว ได้คิวตามลำดับที่มา คนอ่านที่รอเข้าคิวเดียวกัน ไม่มีใครรอนานผิดปกติ",
        "16 Dec 2026", "Fair turns", "Writers on one file in one program take turns in the order they came; waiting readers join the same line; nobody waits unduly"),
    ("ti-shield-check", "16 ธ.ค. 2569", "ทนขึ้น", "คำสั่งซ้อนลึกบนสแตกเล็กไม่ล้ม, ไฟล์เสียที่ fuzz เจอไม่ขยายไฟล์อีก, ดิสก์เต็มกลาง commit คืนไฟล์เดิม, DECIMAL และ b'0101' แบบ MySQL, ชุดทดสอบของ Phai ERP 14 ชุดผ่าน",
        "16 Dec 2026", "Sturdier", "Deep statements on a small stack never crash, a damaged file fuzzing found no longer grows the file, a full disk mid-commit puts the file back, DECIMAL and b'0101' as MySQL has them, Phai ERP's 14 suites pass"),
    ("ti-database-import", "6 ธ.ค. 2569", "นำเข้าสคริปต์ MySQL / MariaDB", "ไฟล์ .sql จาก mysqldump หรือ phpMyAdmin เข้า Phai SQL ได้ตรงๆ ด้วย phai-sql-server --import หรือปุ่มใน Phai Database Studio เข้าทั้งหมดหรือไม่เข้าเลย ทดสอบกับ Phai ERP 125 ตาราง 8,957 แถว ตรงทุกตาราง และแปลงสคริปต์ MySQL เป็น SQL ของ Phai SQL ได้",
        "6 Dec 2026", "Import a MySQL / MariaDB script", "A .sql from mysqldump or phpMyAdmin straight into Phai SQL, with phai-sql-server --import or a button in Phai Database Studio; all of it or nothing. Tested on Phai ERP: 125 tables, 8,957 rows, every one the same. A MySQL script converted to Phai SQL's SQL too"),
    ("ti-building-store", "6 ธ.ค. 2569", "Phai ERP บน Phai SQL ก้าวแรก", "ติดตั้งผ่านหน้าติดตั้งจริงของ ERP ชุดทดสอบติดตั้ง ข้อมูลหลัก และคลังสินค้า ผ่านครบ ซื้อ ขาย ผลิต บัญชี ผ่านเกือบหมด",
        "6 Dec 2026", "Phai ERP on Phai SQL: a first step", "Installed through the ERP's real installer; its suites for installing, master data and inventory pass in full; purchasing, sales, production and accounting nearly all"),
    ("ti-sql", "6 ธ.ค. 2569", "SQL แบบ MySQL รับเพิ่ม", "ฟังก์ชันวันที่ (ตรวจกับ MySQL 8.0.27 ตรงทั้ง 81 ข้อ), ON UPDATE CURRENT_TIMESTAMP, UPDATE ... JOIN, SELECT ... FOR UPDATE, DROP DATABASE และเขตเวลาของเซิร์ฟเวอร์ --time-zone +07:00",
        "6 Dec 2026", "More of MySQL's SQL", "Date functions (81 answers, all the same as MySQL 8.0.27's), ON UPDATE CURRENT_TIMESTAMP, UPDATE ... JOIN, SELECT ... FOR UPDATE, DROP DATABASE, and the server's time zone with --time-zone +07:00"),
    ("ti-brand-rust", "5 ธ.ค. 2569", "Rust เร็วกว่า C: วัดใหม่ทั้งชุด", "เทียบ SQLite (ภาษา C) ชนะ 8 จาก 9 งาน commit ทีละแถวที่เคยแพ้ 1.3 เท่า ตอนนี้เสมอ ผ่านเซิร์ฟเวอร์ commit ทีละแถวชนะ MySQL ทุกรอบ",
        "5 Dec 2026", "Rust faster than C: measured again", "Against SQLite (written in C) it wins 8 of 9 tasks; single-row commits, 1.3× slower before, are now even. Through the server, single-row commits beat MySQL in every round"),
    ("ti-restore", "5 ธ.ค. 2569", "คืนข้อมูลจาก backup ขณะไฟล์เปิดอยู่", "restore_from เขียน backup ทับฐานข้อมูลที่โปรแกรมอื่นเปิดอยู่ในทรานแซกชันเดียว แบบ backup API ของ SQLite ทุกคนเห็นของเก่าหรือของใหม่ ไม่เห็นครึ่งๆ ไฟดับก็ไม่เสีย Phai Database Studio ใช้แล้ว",
        "5 Dec 2026", "Restore a backup while the file is open", "restore_from writes a backup over a database other programs have open, as one transaction, as SQLite's backup API does: everyone sees the old or the new, never half; a power cut leaves one or the other. Phai Database Studio uses it"),
    ("ti-app-window", "4 ธ.ค. 2569", "ทุกโปรแกรมของ Phai Studio ใช้ Phai SQL", "โปรแกรมที่สร้างด้วย Phai Studio เปิดไฟล์ฐานข้อมูลด้วย Phai SQL เป็นค่าเริ่มต้น ไม่มี SQLite ภาษา C ข้างใน ใส่รหัสผ่านเมื่อไรไฟล์ก็เข้ารหัสทันที",
        "4 Dec 2026", "Every Phai Studio program runs on Phai SQL", "Programs made with Phai Studio open their database files with Phai SQL by default: no C SQLite inside, and a password encrypts the file"),
    ("ti-brand-ubuntu", "4 ธ.ค. 2569", "Phai SQL บน Linux", "ไฟล์เดียวสำหรับ Linux 64-bit พร้อมตัวติดตั้งเป็น service (OpenRC, systemd) ทดสอบบน Alpine ทั้ง PHP, การเข้ารหัสฐานข้อมูล และ reboot",
        "4 Dec 2026", "Phai SQL on Linux", "One file for 64-bit Linux with an installer as a service (OpenRC, systemd); tested on Alpine with PHP, encrypted databases and a reboot"),
    ("ti-certificate", "4 ธ.ค. 2569", "TLS ด้วย Rust ล้วน", "ใช้ไฟล์ใบรับรอง PEM (เช่นของ Let's Encrypt) ได้ทุกระบบ ด้วย rustls กับ RustCrypto ไม่พึ่ง OpenSSL ทดสอบกับ mysql และ PHP ทั้ง TLS 1.3 และ 1.2",
        "4 Dec 2026", "TLS in Rust all through", "PEM certificate files (Let's Encrypt's, say) on every system, with rustls and RustCrypto, no OpenSSL; tested with mysql and PHP, TLS 1.3 and 1.2"),
    ("ti-lock", "4 ธ.ค. 2569", "เซิร์ฟเวอร์เปิดฐานข้อมูลเข้ารหัสได้", "PHAI CREATE DATABASE ... ENCRYPTED และ UNLOCK สั่งจากโปรแกรม MySQL ตัวไหนก็ได้ ทั้ง Windows และ Linux เฉพาะเจ้าของ รหัสผ่านไม่ลง log (REMEMBER KEY เฉพาะ Windows)",
        "4 Dec 2026", "The server opens encrypted databases", "PHAI CREATE DATABASE ... ENCRYPTED and UNLOCK from any MySQL program, on Windows and Linux; an owner's only; no password in the log (REMEMBER KEY on Windows only)"),
    ("ti-shield-check", "4 ธ.ค. 2569", "พิสูจน์ว่าไม่มีอะไรหลุดลงดิสก์", "เทสต์ค้นข้อความลับในไฟล์ ใน journal และในไฟล์ชั่วคราว ระหว่างที่งานยังทำอยู่ ไม่พบ",
        "4 Dec 2026", "Proved: nothing leaks to the disk", "Tests look for the secret text in the file, the journal and the temporary files while the work runs, and find none"),
    ("ti-bug-off", "3 ธ.ค. 2569", "ไฟล์เสียไม่ทำให้ล่ม", "ไฟล์เสียสองแบบที่ fuzzing เจอ ตอบว่าไฟล์เสียแทนการล่ม",
        "3 Dec 2026", "A damaged file doesn't crash it", "Two kinds of damaged file that fuzzing found are refused as damaged instead of crashing"),
    ("ti-school", "2 ธ.ค. 2569", "เรียน SQL กับ Phai", "คู่มือภาษาไทยและอังกฤษ 36 บท ทุกตัวอย่างรันบน Phai SQL และ SQLite",
        "2 Dec 2026", "Learn SQL with Phai", "A 36-chapter guide in Thai and English, every example run on Phai SQL and SQLite"),
];

pub const SEC: [Card; 6] = [
    ("ti-eye-off", "ไม่เห็นแม้แต่ชื่อตาราง", "ทุกหน้าของไฟล์เข้ารหัสด้วย AES-256 รวมหัวไฟล์และโครงสร้าง โปรแกรมฐานข้อมูลทั่วไปเปิดแล้วได้คำตอบว่า \"ไม่ใช่ฐานข้อมูล\"",
        "Not even the table names", "Every page of the file is encrypted with AES-256, its header and structure too. Other database programs say it is \"not a database\"."),
    ("ti-key", "รหัสผิดตัวเดียวก็เปิดไม่ได้", "กุญแจได้จากรหัสผ่านผ่าน PBKDF2-HMAC-SHA512 256,000 รอบ การเดารหัสทีละตัวจึงช้ามากโดยตั้งใจ",
        "One wrong character, no entry", "The key comes from the password through PBKDF2-HMAC-SHA512, 256,000 rounds, so guessing passwords one by one is slow on purpose."),
    ("ti-fingerprint", "แก้ไฟล์แม้ 1 bit ก็รู้", "ทุกหน้ามีลายเซ็น HMAC-SHA512 ตรวจก่อนอ่านทุกครั้ง หน้าที่ถูกแก้ถูกปฏิเสธ ไม่ถูกอ่านเป็นข้อมูลผิดๆ",
        "One changed bit is caught", "Every page carries an HMAC-SHA512, checked before it is read. A changed page is refused, never read as wrong data."),
    ("ti-files", "ไฟล์ข้างเคียงก็ไม่รั่ว", "journal, WAL และไฟล์ชั่วคราวตอนเรียงข้อมูลใหญ่ เข้ารหัสทั้งหมด ข้อมูลไม่เคยลงดิสก์เป็นข้อความที่อ่านได้",
        "Nothing leaks beside it", "The journal, the WAL and the temporary files of a big sort are encrypted too. The data never lies on disk as readable text."),
    ("ti-users", "รหัสผ่านแยกรายคน", "แต่ละคนมีรหัสของตัวเอง เพิ่มหรือถอดคนออกได้ มีกุญแจกู้คืนไว้พิมพ์เก็บ และใช้บัญชี Windows แทนการพิมพ์รหัสได้",
        "A password for each person", "Each person has their own password, added or removed on their own; a recovery key to print and keep; or the Windows account instead of typing one."),
    ("ti-test-pipe", "พิสูจน์ด้วยเทสต์", "เทสต์ค้นหาข้อความลับในทุกไฟล์ที่ลงดิสก์จริง ระหว่างที่งานยังทำอยู่ และเปิดสลับกับ SQLCipher 4 ได้ทั้งสองทาง",
        "Proved by tests", "Tests search every file that reaches the disk for the secret text, while the work is still running, and files open in SQLCipher 4 both ways."),
];

/// (Thai heading, Thai text, English heading, English text)
pub const PROOF: [(&str, &str, &str, &str); 3] = [
    ("622 / 622", "ไฟล์ของชุดทดสอบ SQL มาตรฐาน ผ่านทั้งหมด: 5,729,093 query และ 210,786 statement ผิด 0 (รันล่าสุด 16 ธ.ค. 2569)",
        "622 / 622", "files of the standard SQL test suite pass: 5,729,093 queries and 210,786 statements, 0 wrong (last run 16 December 2026)"),
    ("ไฟดับได้ทุกจังหวะ", "จำลองไฟดับทุกขั้นของการบันทึก (รวมเขียนครึ่งหน้า) ทั้งแบบปกติ WAL และเข้ารหัส ไฟล์อยู่ในสภาพก่อนหรือหลังเสมอ",
        "Power cut at any moment", "a cut simulated at every step of a commit (half-written pages too), plain, WAL and encrypted: the file is always as before or after"),
    ("ไฟล์เสียไม่ทำให้พัง", "ทดสอบด้วยไบต์มั่ว (fuzzing) ไฟล์ที่เสียได้คำตอบว่า \"ไฟล์เสีย\" ไม่ใช่โปรแกรมค้างหรือหลุด",
        "A damaged file is no crash", "fuzzed with random bytes: a damaged file gets the answer \"damaged\", never a hang or a crash"),
];

// ---- speed against SQLite and MySQL (docs/facts.md) ----
// The 100,000-row work and the server measured 2026-12-05 afternoon on a quiet machine
// (docs/bench-logs/2026-12-05); 10 million rows 2026-12-03 night (docs/bench-logs/2026-12-03-night).
// The owner (2026-12-05): say Rust is faster than C, with the facts. The owner (2026-12-02): show them
// by name; where Phai SQL is slower, say it will be made better.

/// One row: (Thai label, English label, Phai SQL, the other, verdict kind, factor).
pub type Row = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

pub struct Table {
    pub h: (&'static str, &'static str),
    pub cond: (&'static str, &'static str),
    pub other: &'static str,
    pub rows: &'static [Row],
}

pub const SPEED: [Table; 4] = [
    Table {
        h: ("Phai SQL กับ SQLite 3.54.1: งานเดียวกัน 100,000 แถว", "Phai SQL and SQLite 3.54.1: the same work on 100,000 rows"),
        cond: ("ในโปรแกรมเดียวกัน โหมด WAL ทั้งคู่ วินาที (ค่าดีที่สุดของแต่ละฝั่ง สลับกัน 3 คู่) วัด 5 ธ.ค. 2569", "In one program, WAL mode each, seconds (best of each side, 3 pairs taken by turns), measured 5 December 2026"),
        other: "SQLite",
        rows: &[
            ("insert ใน transaction เดียว", "Insert in one transaction", "0.160", "0.201", "win", "1.3"),
            ("commit ทีละแถว 500 ครั้ง", "500 single-row commits", "0.055", "0.053", "even", ""),
            ("ค้นด้วย id 20,000 ครั้ง", "20,000 lookups by id", "0.059", "0.068", "win", "1.2"),
            ("ค้นผ่าน index 5,000 ครั้ง", "5,000 lookups by index", "0.022", "0.042", "win", "1.9"),
            ("count, sum, avg ×5", "count, sum, avg ×5", "0.019", "0.037", "win", "1.9"),
            ("GROUP BY ×5", "GROUP BY ×5", "0.075", "0.220", "win", "2.9"),
            ("อ่านทุกแถว", "Read every row", "0.029", "0.039", "win", "1.3"),
            ("UPDATE ทุกแถว", "UPDATE every row", "0.032", "0.035", "win", "1.1"),
            ("DELETE ครึ่งตาราง", "DELETE half", "0.060", "0.208", "win", "3.5"),
            ("หน่วยความจำสูงสุด (MB)", "Peak memory (MB)", "38.8", "31.3", "more%", "24"),
        ],
    },
    Table {
        h: ("Phai SQL กับ SQLite 3.54.1: อ่านตาราง 10 ล้านแถว", "Phai SQL and SQLite 3.54.1: reading a 10-million-row table"),
        cond: ("ไฟล์เดียวกัน, page cache 8 MB ทั้งคู่, มิลลิวินาที (ค่าดีที่สุดจาก 3 รอบ วัด 2 ครั้ง) วัด 3 ธ.ค. 2569", "The same file, an 8 MB page cache each, milliseconds (best of 3, measured twice), measured 3 December 2026"),
        other: "SQLite",
        rows: &[
            ("ค้นด้วย id", "Look up by id", "0.03", "0.08", "win", "2.5–2.7"),
            ("ค้นด้วยชื่อ (index)", "Look up by an indexed name", "0.04", "0.08", "win", "2–2.5"),
            ("ช่วงของชื่อ (index range)", "A range of names (index range)", "0.43", "7.22", "win", "17"),
            ("หน้าจอแรก 50 แถว", "The first screen of 50", "0.09", "0.25", "win", "2.8–2.9"),
            ("กระโดดไปกลางตาราง", "Jump to the middle", "0.10", "0.28", "win", "2.1–2.8"),
            ("count(*) ทั้งตาราง", "count(*) of the whole table", "80", "244", "win", "3.1–3.4"),
            ("sum และ avg ทั้งตาราง", "sum and avg over all", "724", "1,187", "win", "1.6–1.8"),
            ("กรองโดยไม่มี index", "A filter with no index", "719", "1,271", "win", "1.6–1.8"),
            ("group by เดือน", "Group by month", "2,924", "11,094", "win", "3.8"),
            ("เรียงโดยไม่มี index (10 แถวแรก)", "Sort with no index (top 10)", "682", "1,452", "win", "2.1"),
        ],
    },
    Table {
        h: ("Phai SQL กับ SQLite 3.54.1: เขียน 10 ล้านแถว", "Phai SQL and SQLite 3.54.1: writing 10 million rows"),
        cond: ("cache 8 MB ทั้งคู่, บันทึกลงดิสก์ทุก commit, วินาที (ค่าดีที่สุดจาก 2 คู่ ผลเทียบเป็นช่วงของแต่ละคู่) วัด 3 ธ.ค. 2569", "An 8 MB cache each, every commit flushed to disk, seconds (best of 2 pairs; the comparison is the range over the pairs), measured 3 December 2026"),
        other: "SQLite",
        rows: &[
            ("insert 10 ล้านแถว", "Insert 10 million rows", "209.8", "251.0", "win", "1.2–1.4"),
            ("UPDATE หนึ่งในสิบ", "UPDATE a tenth", "18.7", "44.2", "win", "2.3–2.4"),
            ("DELETE หนึ่งในสิบ", "DELETE a tenth", "8.5", "30.1", "win", "3.5–4.3"),
            ("RAM สูงสุด (MB)", "Peak RAM (MB)", "26", "16–20", "more", "1.3–1.6"),
        ],
    },
    Table {
        h: ("Phai SQL Server กับ MySQL 8.0: ผ่านเครือข่ายจาก PHP", "Phai SQL Server and MySQL 8.0: over the network from PHP"),
        cond: ("PHP 8.2 mysqli ผ่าน TCP, 100,000 แถว, MySQL ใช้ค่าปกติ (buffer pool 128 MB, flush ทุก commit), วินาที (ค่าดีที่สุดจาก 3 รอบ ผลเทียบเป็นช่วงของแต่ละรอบ) วัด 5 ธ.ค. 2569", "PHP 8.2 mysqli over TCP, 100,000 rows, MySQL as it comes (128 MB buffer pool, every commit flushed), seconds (best of 3 rounds; the comparison is the range over the rounds), measured 5 December 2026"),
        other: "MySQL",
        rows: &[
            ("insert ใน transaction เดียว", "Insert in one transaction", "10.59", "9.92", "even", ""),
            ("commit ทีละแถว 500 ครั้ง", "500 single-row commits", "0.156", "0.173", "win", "1.1–1.4"),
            ("ค้นด้วย id 20,000 ครั้ง", "20,000 lookups by id", "1.53", "2.13", "win", "1.1–2.0"),
            ("ค้นผ่าน index 5,000 ครั้ง", "5,000 lookups by index", "0.355", "0.637", "win", "1.2–2.4"),
            ("count, sum, avg ×5", "count, sum, avg ×5", "0.023", "0.091", "win", "3.8–4.2"),
            ("GROUP BY ×5", "GROUP BY ×5", "0.088", "0.255", "win", "2.3–3.1"),
            ("อ่านทุกแถว", "Read every row", "0.082", "0.104", "win", "1.0–1.3"),
            ("UPDATE ทุกแถว", "UPDATE every row", "0.040", "0.216", "win", "5.4–7.4"),
            ("DELETE ครึ่งตาราง", "DELETE half", "0.132", "0.229", "win", "1.5–1.8"),
            ("หน่วยความจำสูงสุด (MB)", "Peak memory (MB)", "26.5", "24.9", "more%", "6"),
        ],
    },
];

/// The verdict of a row: its class (`win`, `lose`, `even`) and its words in the page's language.
pub fn verdict(req: &Request, kind: &str, x: &str) -> (&'static str, String) {
    let th = req.lang() != "en";
    let t = match kind {
        "win" => if th { format!("เร็วกว่า {x} เท่า") } else { format!("{x}× faster") },
        "lose" => if th { format!("ช้ากว่า {x} เท่า") } else { format!("{x}× slower") },
        "lose%" => if th { format!("ช้ากว่า {x}%") } else { format!("{x}% slower") },
        "more" => if th { format!("มากกว่า {x} เท่า") } else { format!("{x}× more") },
        "more%" => if th { format!("มากกว่า {x}%") } else { format!("{x}% more") },
        "less%" => if th { format!("น้อยกว่า {x}%") } else { format!("{x}% less") },
        _ => (if th { "พอๆ กัน" } else { "about even" }).to_string(),
    };
    let c = match kind {
        "win" | "less%" => "win",
        "lose" | "lose%" | "more" | "more%" => "lose",
        _ => "even",
    };
    (c, t)
}

// ---- the family (Phai Suite left out: the owner ended it on 2026-12-18) ----

/// (address, Thai name, Thai line, English name, English line, logo in assets/family, or a ti- icon)
pub type Kin = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

pub const FAMILY: [Kin; 8] = [
    ("https://phai-studio.monrak.net/", "Phai Studio", "เขียนโปรแกรม Windows ด้วย Rust ออกแบบหน้าจอแบบลากวาง",
        "Phai Studio", "Build Windows programs in Rust, screens designed by drag and drop", "phai-studio.svg"),
    ("https://phai-dbstudio.monrak.net/", "Phai Database Studio", "ดูแลฐานข้อมูลทั้งไฟล์และเซิร์ฟเวอร์ หน้าจอภาษาไทย",
        "Phai Database Studio", "Care for databases, files and servers, in Thai", "phai-dbstudio.png"),
    ("https://phai-os.monrak.net/", "ระบบปฏิบัติการไผ่ · Phai OS", "ระบบปฏิบัติการของไผ่ Phai Server และ Phai Desktop เขียนด้วย Rust ทำงานได้โดยไม่ต้องต่อเน็ต",
        "Phai OS", "Phai's own operating system, Phai Server and Phai Desktop, written in Rust; works with no internet", "phai-os.svg"),
    ("https://phai-erp.monrak.net/", "Phai ERP", "ERP ภาษาไทย จัดซื้อ ขาย คลัง ผลิต บัญชี และภาษีไทย",
        "Phai ERP", "A Thai ERP: purchasing, sales, inventory, production, accounting and Thai tax", "phai-erp.svg"),
    ("https://phai-desk.monrak.net/", "Phai Desk", "รีโมทและดูแลเครื่อง Windows ในสำนักงาน",
        "Phai Desk", "Remote support and care for the office's Windows computers", "phai-desk.svg"),
    ("https://www.monrak.net/#products", "Phai Sign", "เร็ว ๆ นี้ · ให้คู่ค้าและลูกค้านอกบริษัทเซ็นเอกสารออนไลน์ได้ ผลกลับเข้า Phai ERP พร้อมหลักฐานการลงนาม",
        "Phai Sign", "Coming soon · Partners and customers sign documents online, the result back in Phai ERP with proof of signing", "phai-sign.svg"),
    ("https://www.monrak.net/#products", "Phai AI", "อยู่ในแผน · กล่อง AI ที่ตั้งในบริษัท ถามข้อมูลและเอกสารของบริษัทเป็นภาษาคนได้ ข้อมูลไม่ออกไปนอกบริษัท",
        "Phai AI", "Planned · An AI box in the company: ask its data and documents in plain words, nothing leaves the company", "ti-sparkles"),
    ("https://www.monrak.net/#products", "PhaiCity", "เร็ว ๆ นี้ · เกมสร้างและบริหารเมือง 3 มิติธีมไทย เล่นบนเว็บเบราว์เซอร์",
        "PhaiCity", "Coming soon · A 3D city-building game with a Thai look, played in the browser", "phaicity.png"),
];

pub const MORE: [Kin; 3] = [
    ("https://desktopserver.monrak.net/", "Monrak Desktop Server", "Apache, MySQL และ PHP บน Windows ติดตั้งครั้งเดียวใช้ได้ทันที",
        "Monrak Desktop Server", "Apache, MySQL and PHP on Windows, installed once and ready", "desktopserver.png"),
    ("https://desktopaccess.monrak.net/", "Monrak Desktop Access", "รีโมตเดสก์ท็อปสำหรับองค์กร ใช้ผ่าน LAN และ VPN ไม่พึ่งเซิร์ฟเวอร์ภายนอก",
        "Monrak Desktop Access", "Remote desktop for organizations over LAN and VPN, no outside server", "desktopaccess.png"),
    ("https://www.monrak.net/", "Monrak Net", "บ้านของซอฟต์แวร์ตระกูลไผ่ ตั้งแต่ปี 2545",
        "Monrak Net", "The home of the Phai family, since 2002", "monrak.png"),
];

/// The logo's address: `assets/family/x.svg` with this version in it.
pub fn family_logo(logo: &str) -> String {
    crate::phs_site::BUILD.asset(&format!("/assets/family/{logo}"))
}

/// An old address of the PHP site, and where it is now (pages/[...rest].rs): `None` when it was
/// never one. `/learn/th/02-select.html` → `/learn/th/02-select`, `/index.php` → `/`.
pub fn old_address(path: &str) -> Option<String> {
    match path {
        "/index.php" | "/index.html" => return Some("/".into()),
        "/learn/index.html" | "/learn/index.php" => return Some("/learn".into()),
        _ => {}
    }
    for lang in ["th", "en"] {
        let Some(name) = path.strip_prefix("/learn/").and_then(|p| p.strip_prefix(lang)).and_then(|p| p.strip_prefix('/')) else { continue };
        let Some(name) = name.strip_suffix(".html") else { continue };
        if name == "index" {
            return Some(format!("/learn/{lang}"));
        }
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Some(format!("/learn/{lang}/{name}"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_as_the_php_wrote_them() {
        assert_eq!(parse_counts("{\"downloads\":42,\"visitors\":103}"), Some(Counts { downloads: 42, visitors: 103 }));
        assert_eq!(parse_counts(" { \"visitors\" : 7 }\n"), Some(Counts { downloads: 0, visitors: 7 }));
        assert_eq!(parse_counts("{}"), Some(Counts::default()));
        // broken by hand or cut short: never read as 0 and written over
        for bad in ["", "{\"downloads\":", "{\"downloads\":\"x\"}", "downloads 4", "{\"downloads\":-1}"] {
            assert_eq!(parse_counts(bad), None, "{bad}");
        }
    }

    #[test]
    fn counting_adds_and_keeps_a_broken_file() {
        let dir = std::env::temp_dir().join(format!("phai-sql-site-counts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        count_in(&dir, 1, 0).unwrap();
        count_in(&dir, 0, 1).unwrap();
        count_in(&dir, 1, 0).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("counts.json")).unwrap(), "{\"downloads\":2,\"visitors\":1}");
        // many at once (the server's threads): none lost
        let ts: Vec<_> = (0..8).map(|_| { let d = dir.clone(); std::thread::spawn(move || for _ in 0..10 { count_in(&d, 1, 1).unwrap() }) }).collect();
        // count_in alone takes only the file lock: these threads stand for two processes at the swap
        for t in ts {
            t.join().unwrap();
        }
        assert_eq!(parse_counts(&std::fs::read_to_string(dir.join("counts.json")).unwrap()), Some(Counts { downloads: 82, visitors: 81 }));
        std::fs::write(dir.join("counts.json"), "garbage").unwrap();
        assert!(count_in(&dir, 1, 0).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("counts.json")).unwrap(), "garbage");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_addresses_go_to_their_new_place() {
        let o = |p: &str| old_address(p);
        assert_eq!(o("/index.php").as_deref(), Some("/"));
        assert_eq!(o("/learn/index.html").as_deref(), Some("/learn"));
        assert_eq!(o("/learn/th/index.html").as_deref(), Some("/learn/th"));
        assert_eq!(o("/learn/en/index.html").as_deref(), Some("/learn/en"));
        assert_eq!(o("/learn/th/02-select.html").as_deref(), Some("/learn/th/02-select"));
        assert_eq!(o("/learn/en/36-cheatsheet.html").as_deref(), Some("/learn/en/36-cheatsheet"));
        for none in ["/learn/fr/02-select.html", "/learn/th/.html", "/learn/th/a/b.html", "/learn/th/X.html", "/learn/thx/1.html", "/x.html", "/learn/th/02-select", "/release.json"] {
            assert_eq!(o(none), None, "{none}");
        }
    }

    #[test]
    fn numbers_as_the_php_showed_them() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(mb(3072498), "2.9");
    }
}
