//! The program's words in Thai. The English is the key. The test fails on a sentence the program
//! shows with no Thai, so none is forgotten.

pub static THAI: &[(&str, &str)] = &[
    ("Ready", "พร้อม"),
    ("&File", "&ไฟล์"),
    ("Add Connection...", "เพิ่มการเชื่อมต่อ..."),
    ("Remove Connection", "เอาการเชื่อมต่อออก"),
    ("Exit", "ออก"),
    ("&View", "&มุมมอง"),
    ("Refresh", "โหลดใหม่"),
    ("Name", "ชื่อ"),
    ("Type", "ชนิด"),
    ("Null", "ว่างได้"),
    ("Key", "คีย์"),
    ("Default", "ค่าเริ่มต้น"),
    ("Choose a file", "เลือกไฟล์"),
    ("An encrypted file needs its password", "ไฟล์ที่เข้ารหัสต้องใส่รหัสผ่าน"),
    ("Type the server's host", "พิมพ์ชื่อเครื่องหรือที่อยู่ของเซิร์ฟเวอร์"),
    ("Connected: {0}", "เชื่อมต่อได้: {0}"),
    ("Add Connection", "เพิ่มการเชื่อมต่อ"),
    ("phai-sql file", "ไฟล์ phai-sql"),
    ("Server", "เซิร์ฟเวอร์"),
    ("File", "ไฟล์"),
    ("Browse...", "เลือก..."),
    ("Encrypted", "เข้ารหัส"),
    ("Password", "รหัสผ่าน"),
    ("Kind", "ชนิด"),
    ("Host", "เครื่อง"),
    ("Port", "พอร์ต"),
    ("User", "ผู้ใช้"),
    ("Database", "ฐานข้อมูล"),
    ("Test connection", "ทดสอบการเชื่อมต่อ"),
    ("view", "วิว"),
    ("{0} connection(s)", "{0} การเชื่อมต่อ"),
    ("Remove {0} from the list?", "เอา {0} ออกจากรายการไหม?"),
    ("{0}: {1} column(s)", "{0}: {1} คอลัมน์"),
];

/// Names, the same in Thai.
pub static KEEP: &[&str] = &["Phai Database Studio", "MySQL / MariaDB", "PostgreSQL"];

/// Thai when started with `--thai`, else English.
pub fn load() {
    phai_ui::text::add(THAI);
    phai_ui::text::keep(KEEP);
    phai_ui::text::set_thai(std::env::args().any(|a| a == "--thai"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_sentence_has_thai() {
        phai_ui::text::add(super::THAI);
        phai_ui::text::keep(super::KEEP);
        let mut used: Vec<String> = crate::main_window_ui::TEXTS.iter().map(|s| s.to_string()).collect();
        used.extend(phai_ui::text::scan(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")), &["main_window_ui.rs"]));
        assert_eq!(phai_ui::text::problems(&used), Vec::<String>::new());
    }
}
