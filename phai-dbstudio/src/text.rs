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
    ("&Table", "&ตาราง"),
    ("New Table...", "ตารางใหม่..."),
    ("Design Table...", "ออกแบบตาราง..."),
    ("Delete Table...", "ลบตาราง..."),
    ("Choose a connection or a database first", "เลือกการเชื่อมต่อหรือฐานข้อมูลก่อน"),
    ("A view is not designed here: it is a query", "วิวออกแบบที่นี่ไม่ได้ เพราะวิวคือคำสั่ง query"),
    ("Choose a table first", "เลือกตารางก่อน"),
    ("Delete {0} and every row in it? This cannot be undone.", "ลบ {0} พร้อมทุกแถวในนั้นไหม? ย้อนกลับไม่ได้"),
    ("A table needs a name", "ตารางต้องมีชื่อ"),
    ("A table needs at least one column", "ตารางต้องมีอย่างน้อยหนึ่งคอลัมน์"),
    ("(new table)", "(ตารางใหม่)"),
    ("Table Designer", "ออกแบบตาราง"),
    ("No changes", "ไม่มีอะไรเปลี่ยน"),
    ("A file's table can only add and rename columns; any other change makes the table anew, its rows kept.", "ตารางในไฟล์ทำได้แค่เพิ่มและเปลี่ยนชื่อคอลัมน์ การเปลี่ยนแบบอื่นจะสร้างตารางใหม่โดยเก็บแถวเดิมไว้"),
    ("This change makes the table anew and copies its rows into it. Save?", "การเปลี่ยนนี้จะสร้างตารางใหม่แล้วคัดลอกแถวเดิมเข้าไป บันทึกไหม?"),
    ("Saving...", "กำลังบันทึก..."),
    ("Close without saving the changes?", "ปิดโดยไม่บันทึกสิ่งที่แก้ไหม?"),
    ("{0} has no data type", "{0} ยังไม่มีชนิดข้อมูล"),
    ("Two columns are named {0}", "มีสองคอลัมน์ชื่อ {0}"),
    ("Index {0} names {1}, which is not a column", "ดัชนี {0} อ้างถึง {1} ซึ่งไม่ใช่คอลัมน์"),
    ("Index {0} has no columns", "ดัชนี {0} ยังไม่มีคอลัมน์"),
    ("Foreign key {0} names {1}, which is not a column", "foreign key {0} อ้างถึง {1} ซึ่งไม่ใช่คอลัมน์"),
    ("Foreign key {0} needs as many referenced columns as columns", "foreign key {0} ต้องมีคอลัมน์ที่อ้างถึงเท่ากับจำนวนคอลัมน์"),
    ("{0} statement(s) to run", "จะรัน {0} คำสั่ง"),
    ("Saved {0}", "บันทึก {0} แล้ว"),
    ("Not saved: {0}", "ยังไม่ได้บันทึก: {0}"),
    ("Table name", "ชื่อตาราง"),
    ("Columns", "คอลัมน์"),
    ("Indexes", "ดัชนี"),
    ("Foreign keys", "Foreign key"),
    ("Data type", "ชนิดข้อมูล"),
    ("Allow nulls", "ว่างได้"),
    ("Primary key", "คีย์หลัก"),
    ("Auto number", "เลขอัตโนมัติ"),
    ("Add", "เพิ่ม"),
    ("Remove", "เอาออก"),
    ("Move up", "เลื่อนขึ้น"),
    ("Move down", "เลื่อนลง"),
    ("Unique", "ไม่ซ้ำ"),
    ("References table", "ตารางที่อ้างถึง"),
    ("Referenced columns", "คอลัมน์ที่อ้างถึง"),
    ("On delete", "เมื่อลบ"),
    ("On update", "เมื่อแก้"),
    ("Save", "บันทึก"),
    ("No such file: {0}", "ไม่มีไฟล์: {0}"),
    ("No such file yet: OK makes a new, empty one", "ยังไม่มีไฟล์นี้: กด OK จะสร้างไฟล์ใหม่ที่ว่างเปล่า"),
    ("{0} is not there. Make a new, empty database file?", "ไม่มี {0} สร้างไฟล์ฐานข้อมูลใหม่ที่ว่างเปล่าไหม?"),
];

/// Names, the same in Thai.
pub static KEEP: &[&str] = &["Phai Database Studio", "MySQL / MariaDB", "PostgreSQL", "SQL"];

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
