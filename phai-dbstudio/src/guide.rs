//! The SQL guide as web pages, as Phai Studio's own guide is: a sidebar of chapters, the story of
//! what SQL is and where to start, the practice data shown table by table with its diagram, then
//! every lesson with its example, the rows that example really gives (run on the practice data by
//! phai-sql as the pages are made, so they are never out of date) and its exercise.
//!
//! The pages are made in the language the program shows, into `lessons\guide\` beside the
//! settings, each time the Lessons window opens. In the Lessons window (WebView2) a "Try it"
//! button sends its SQL to the window, which puts it in the SQL box and runs it; in an ordinary
//! browser the button copies the SQL instead.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::lessons::{self, Words, LESSONS};
use phai_data::Grid;

/// Pictures of the program's windows on the practice data, in English and Thai, kept beside the
/// sources (`guide\*.png`, taken by selftest's `lessons_picture` and `guide_pictures`), written
/// beside the pages.
const PICTURES: [(&str, &[u8]); 16] = [
    ("lessons-window-en.png", include_bytes!("../guide/lessons-window-en.png")),
    ("lessons-window-th.png", include_bytes!("../guide/lessons-window-th.png")),
    ("main-en.png", include_bytes!("../guide/main-en.png")),
    ("main-th.png", include_bytes!("../guide/main-th.png")),
    ("structure-en.png", include_bytes!("../guide/structure-en.png")),
    ("structure-th.png", include_bytes!("../guide/structure-th.png")),
    ("sql-tab-en.png", include_bytes!("../guide/sql-tab-en.png")),
    ("sql-tab-th.png", include_bytes!("../guide/sql-tab-th.png")),
    ("plan-en.png", include_bytes!("../guide/plan-en.png")),
    ("plan-th.png", include_bytes!("../guide/plan-th.png")),
    ("diagram-en.png", include_bytes!("../guide/diagram-en.png")),
    ("diagram-th.png", include_bytes!("../guide/diagram-th.png")),
    ("edit-rows-en.png", include_bytes!("../guide/edit-rows-en.png")),
    ("edit-rows-th.png", include_bytes!("../guide/edit-rows-th.png")),
    ("query-en.png", include_bytes!("../guide/query-en.png")),
    ("query-th.png", include_bytes!("../guide/query-th.png")),
];

/// A picture of a window in the guide's language, with its caption.
fn picture(thai: bool, name: &str, caption: Words) -> String {
    format!("<img class=\"shot\" src=\"{name}-{}.png\" alt=\"\">\n<p class=\"caption\">{}</p>\n", if thai { "th" } else { "en" }, esc(caption.now_in(thai)))
}

/// The pictures a lesson shows after its example: the same thing done in the program's windows.
fn lesson_pictures(i: usize) -> Vec<(&'static str, Words)> {
    let w = |en, th| Words { en, th };
    match i {
        0 => vec![("main", w("The same tables in the main window: choose one in the Explorer and its Browse tab shows its rows, a page at a time - a SELECT * FROM it.", "ตารางเดียวกันในหน้าต่างหลัก: เลือกตารางใน Explorer แล้วแท็บ 'เรียกดู' จะแสดงแถวทีละหน้า ก็คือ SELECT * FROM ตารางนั้น"))],
        8 => vec![
            ("sql-tab", w("A JOIN in the main window's SQL tab: its fields listed beside the box, Go to run it, the rows and Messages under it.", "JOIN ในแท็บ SQL ของหน้าต่างหลัก: มีรายชื่อฟิลด์ข้างกล่อง กด 'รัน' แล้วผลลัพธ์และข้อความแสดงข้างล่าง")),
            ("diagram", w("View > Database Diagram draws how the tables join: a line from a column that keeps another table's id to that table.", "มุมมอง > แผนภาพฐานข้อมูล วาดให้เห็นว่าตารางเชื่อมกันอย่างไร: เส้นจากคอลัมน์ที่เก็บรหัสของอีกตารางไปยังตารางนั้น")),
        ],
        9 => vec![("query", w("This lesson's example in a Query window (Open in a Query, or File > New Query): customers with no orders show 0.", "ตัวอย่างของบทนี้ในหน้าต่าง Query (ปุ่ม 'เปิดใน Query' หรือ ไฟล์ > Query ใหม่): ลูกค้าที่ไม่เคยสั่งได้ 0"))],
        12 | 13 => vec![("edit-rows", w("Table > Edit Rows changes rows without writing SQL: type in a cell, add or delete rows, then Save - the program writes the INSERT, UPDATE and DELETE for you.", "ตาราง > แก้แถว ใช้แก้ข้อมูลโดยไม่ต้องเขียน SQL: พิมพ์ในช่อง เพิ่มหรือลบแถว แล้วกดบันทึก โปรแกรมเขียน INSERT, UPDATE, DELETE ให้เอง"))],
        14 => vec![("structure", w("A table's Structure tab: its columns with their types and rules, its indexes and foreign keys - what CREATE TABLE said, and changed here without SQL.", "แท็บ 'โครงสร้าง' ของตาราง: คอลัมน์พร้อมชนิดและกฎ index และ foreign key ก็คือสิ่งที่ CREATE TABLE กำหนด และแก้ได้ที่นี่โดยไม่ต้องเขียน SQL"))],
        15 => vec![("plan", w("Plan in the main window's SQL tab (or Table > Display Plan, Ctrl+L): SCAN order_item, before there is an index.", "ปุ่ม 'แผนการรัน' ในแท็บ SQL ของหน้าต่างหลัก (หรือ ตาราง > แสดงแผนการรัน, Ctrl+L): SCAN order_item ก่อนมี index"))],
        _ => vec![],
    }
}

/// At most this many rows of a result are shown in a page; the rest are counted.
const SHOWN_ROWS: usize = 12;

const CSS: &str = r#"
:root { --bg:#ffffff; --text:#1f1f1f; --muted:#5f6368; --line:#ecd6d8; --panel:#fdf6f6; --accent:#d42a3c; --code-bg:#f6f1f1; --note:#fcebed; --ok:#e9f6ef; }
@media (prefers-color-scheme: dark) { :root { --bg:#1e1e1e; --text:#e6e6e6; --muted:#a8a8a8; --line:#3d3033; --panel:#252224; --accent:#e8505f; --code-bg:#2a2627; --note:#3d2226; --ok:#1f3a2f; } }
* { box-sizing: border-box; }
html { font-size: 15px; }
body { margin: 0; background: var(--bg); color: var(--text); font-family: "Leelawadee UI", "Segoe UI", Tahoma, sans-serif; line-height: 1.75; }
.layout { display: flex; min-height: 100vh; }
nav { width: 270px; flex: none; background: var(--panel); border-right: 1px solid var(--line); position: sticky; top: 0; height: 100vh; overflow-y: auto; padding: 16px 10px 24px; font-size: .93rem; }
nav .brand { display: block; font-weight: 700; font-size: 1.05rem; padding: 0 8px 10px; color: var(--text); text-decoration: none; }
nav .group { color: var(--muted); font-size: .8rem; text-transform: uppercase; letter-spacing: .04em; margin: 14px 8px 4px; }
nav a { display: block; padding: 4px 10px; margin: 1px 0; border-radius: 8px; color: var(--text); text-decoration: none; line-height: 1.45; }
nav a:hover { background: var(--line); }
nav a.here { background: var(--note); color: var(--accent); font-weight: 600; }
main { flex: 1; min-width: 0; max-width: 920px; padding: 28px 40px 60px; }
body.embedded nav { display: none; }
body.embedded main { padding: 18px 24px 40px; max-width: none; }
body.embedded .pager { display: none; }
h1 { font-size: 1.7rem; margin: 0 0 4px; line-height: 1.35; }
.lead { color: var(--muted); font-size: 1.08rem; margin: 0 0 18px; }
h2 { font-size: 1.25rem; margin: 28px 0 8px; padding-bottom: 4px; border-bottom: 1px solid var(--line); }
h3 { font-size: 1.05rem; margin: 20px 0 6px; }
code { font-family: "Cascadia Mono", Consolas, monospace; background: var(--code-bg); padding: 1px 5px; border-radius: 5px; font-size: .92em; }
pre { background: var(--code-bg); border: 1px solid var(--line); border-radius: 10px; padding: 12px 14px; overflow-x: auto; margin: 10px 0; }
pre code { background: none; padding: 0; font-size: .95rem; }
.example { position: relative; }
.example button { position: absolute; top: 8px; right: 8px; }
button.try { background: var(--accent); color: #fff; border: 0; border-radius: 8px; padding: 5px 14px; font: inherit; font-weight: 600; cursor: pointer; }
button.try:hover { filter: brightness(1.1); }
table { border-collapse: collapse; margin: 8px 0 14px; font-size: .93rem; }
th, td { border: 1px solid var(--line); padding: 4px 10px; text-align: left; vertical-align: top; }
th { background: var(--panel); }
td.null { color: var(--muted); font-style: italic; }
.result-label { color: var(--muted); font-size: .9rem; margin: 2px 0 0; }
.more { color: var(--muted); font-size: .9rem; }
.try-box { background: var(--note); border-left: 4px solid var(--accent); border-radius: 0 10px 10px 0; padding: 12px 16px; margin: 18px 0; }
.try-box b:first-child { color: var(--accent); }
.tip { background: var(--ok); border-radius: 10px; padding: 10px 14px; margin: 14px 0; }
img.shot { max-width: 100%; border: 1px solid var(--line); border-radius: 10px; margin: 8px 0 4px; }
.caption { color: var(--muted); font-size: .9rem; margin: 0 0 16px; }
.cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 10px; margin: 12px 0; }
.card { display: block; border: 1px solid var(--line); border-radius: 12px; padding: 10px 14px; color: var(--text); text-decoration: none; }
.card:hover { border-color: var(--accent); }
.card b { display: block; }
.card span { color: var(--muted); font-size: .9rem; }
.pager { display: flex; justify-content: space-between; gap: 10px; margin-top: 36px; padding-top: 14px; border-top: 1px solid var(--line); }
.pager a { color: var(--accent); text-decoration: none; }
"#;

const SCRIPT: &str = r#"
var inApp = !!(window.chrome && window.chrome.webview);
if (inApp) document.body.classList.add('embedded');
document.querySelectorAll('button.try').forEach(function (b) {
  b.addEventListener('click', function () {
    var sql = b.getAttribute('data-sql');
    if (inApp) { window.chrome.webview.postMessage(sql); return; }
    navigator.clipboard.writeText(sql).then(function () { var was = b.textContent; b.textContent = b.getAttribute('data-copied'); setTimeout(function () { b.textContent = was; }, 1500); });
  });
});
"#;

/// Words by the language the guide is made in.
fn tr(thai: bool, en: &'static str, th: &'static str) -> &'static str {
    if thai {
        th
    } else {
        en
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A lesson's words as HTML: paragraphs split by blank lines; lines that start with four spaces
/// are code, shown as written.
fn paragraphs(text: &str) -> String {
    let mut out = String::new();
    for block in text.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.is_empty() {
            continue;
        }
        if lines.iter().all(|l| l.starts_with("    ") || l.trim().is_empty()) {
            let code: Vec<&str> = lines.iter().map(|l| l.strip_prefix("    ").unwrap_or(l)).collect();
            let _ = writeln!(out, "<pre><code>{}</code></pre>", esc(&code.join("\n")));
        } else {
            let _ = writeln!(out, "<p>{}</p>", esc(&lines.join(" ")).replace("\n", "<br>"));
        }
    }
    out
}

/// An example's SQL with its Try it button.
fn example(thai: bool, sql: &str) -> String {
    let sql = sql.replace("\r\n", "\n");
    format!(
        "<div class=\"example\"><pre><code>{}</code></pre><button class=\"try\" data-sql=\"{}\" data-copied=\"{}\">{}</button></div>\n",
        esc(&sql),
        esc(&sql),
        tr(thai, "Copied", "คัดลอกแล้ว"),
        tr(thai, "▶ Try it", "▶ ลองเลย")
    )
}

/// A result as a table: its first rows, then how many more.
fn table(thai: bool, g: &Grid) -> String {
    let mut out = String::from("<table><tr>");
    for c in &g.columns {
        let _ = write!(out, "<th>{}</th>", esc(c));
    }
    out.push_str("</tr>\n");
    for r in g.rows.iter().take(SHOWN_ROWS) {
        out.push_str("<tr>");
        for v in r {
            if v == "NULL" {
                out.push_str("<td class=\"null\">NULL</td>");
            } else {
                let _ = write!(out, "<td>{}</td>", esc(v));
            }
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>\n");
    if g.rows.len() > SHOWN_ROWS {
        let _ = writeln!(out, "<p class=\"more\">{}</p>", esc(&format!("{} {} {}", tr(thai, "... and", "... และอีก"), g.rows.len() - SHOWN_ROWS, tr(thai, "more rows", "แถว"))));
    }
    out
}

/// What `sql` gives on a fresh copy of the practice data: the last rows, or what was said.
fn result_of(thai: bool, practice: &Path, sql: &str) -> String {
    let _ = lessons::make(practice);
    let b = lessons::conn(practice).query_sets(None, sql);
    let mut out = String::new();
    let _ = writeln!(out, "<p class=\"result-label\">{}</p>", tr(thai, "What it gives:", "ผลที่ได้:"));
    match b.sets.iter().rev().find(|g| !g.columns.is_empty()) {
        Some(g) => out.push_str(&table(thai, g)),
        None => {
            let n: u64 = b.sets.iter().map(|g| g.affected).sum();
            let _ = writeln!(out, "<p class=\"more\">{}</p>", esc(&format!("{n} {}", tr(thai, "row(s) changed", "แถวถูกเปลี่ยน"))));
        }
    }
    if let Some(e) = &b.error {
        let _ = writeln!(out, "<p class=\"more\">{} <code>{}</code></p>", tr(thai, "It stops with:", "หยุดพร้อมข้อความ:"), esc(e));
    }
    out
}

struct Page {
    file: String,
    title: String,
    body: String,
}

/// The sidebar: the story, then the lessons.
fn nav(thai: bool, pages: &[Page], here: usize) -> String {
    let mut out = format!("<nav><a class=\"brand\" href=\"index.html\">{}</a>", tr(thai, "SQL Lessons", "บทเรียน SQL"));
    for (i, p) in pages.iter().enumerate() {
        if i == 0 {
            let _ = write!(out, "<div class=\"group\">{}</div>", tr(thai, "Start here", "เริ่มต้นที่นี่"));
        }
        if i == 3 {
            let _ = write!(out, "<div class=\"group\">{}</div>", tr(thai, "Lessons", "บทเรียน"));
        }
        let _ = write!(out, "<a href=\"{}\"{}>{}</a>", p.file, if i == here { " class=\"here\"" } else { "" }, esc(&p.title));
    }
    out.push_str("</nav>");
    out
}

/// The file of each lesson: `lesson-01.html`.
pub fn lesson_file(i: usize) -> String {
    format!("lesson-{:02}.html", i + 1)
}

/// The story's three pages, in the guide's language.
fn story(thai: bool, practice: &Path) -> Vec<Page> {
    let what = if thai {
        r#"<h1>SQL คืออะไร</h1>
<p class="lead">ภาษาที่ใช้ถามและจัดการข้อมูลในฐานข้อมูล อ่านง่ายเกือบเหมือนประโยคภาษาอังกฤษ</p>
<h2>ฐานข้อมูลคืออะไร</h2>
<p>ร้านค้า โรงเรียน โรงพยาบาล หรือแอปในมือถือ ล้วนมีข้อมูลที่ต้องเก็บ: ลูกค้า สินค้า ใบสั่งซื้อ คะแนนสอบ ฯลฯ <b>ฐานข้อมูล</b> (database) คือที่เก็บข้อมูลเหล่านี้อย่างเป็นระเบียบ ค้นได้เร็ว และไม่หายแม้ไฟดับกลางคัน</p>
<p>ฐานข้อมูลแบบที่ใช้กันมากที่สุดเก็บข้อมูลเป็น <b>ตาราง</b> (table) คล้ายแผ่นงานใน Excel:</p>
<table><tr><th>id</th><th>name</th><th>city</th></tr><tr><td>1</td><td>Somchai Jaidee</td><td>Bangkok</td></tr><tr><td>2</td><td>Malee Srisuk</td><td>Chiang Mai</td></tr></table>
<ul><li><b>คอลัมน์</b> (column) คือหัวข้อของข้อมูล เช่น name, city</li><li><b>แถว</b> (row) คือข้อมูลหนึ่งรายการ เช่น ลูกค้าหนึ่งคน</li><li>แต่ละแถวมีรหัสที่ไม่ซ้ำกัน (เช่น <code>id</code>) เรียกว่า <b>primary key</b></li></ul>
<h2>แล้ว SQL ล่ะ</h2>
<p><b>SQL</b> (อ่านว่า เอส-คิว-แอล หรือ ซี-เควล) ย่อมาจาก Structured Query Language เป็นภาษาที่ใช้คุยกับฐานข้อมูล บอกมันว่าอยากได้อะไร แล้วฐานข้อมูลจะหาวิธีที่เร็วที่สุดเอง เช่น</p>
<pre><code>SELECT name FROM customer WHERE city = 'Bangkok';</code></pre>
<p>อ่านตรงตัวว่า "เลือก name จากตาราง customer ที่ city เป็น Bangkok" คุณบอกแค่ <i>อยากได้อะไร</i> ไม่ต้องบอก <i>ทำอย่างไร</i></p>
<h2>SQL ใช้ทำอะไรได้บ้าง</h2>
<table><tr><th>งาน</th><th>คำสั่ง</th><th>บทที่</th></tr>
<tr><td>อ่าน ค้นหา เรียง สรุปข้อมูล</td><td><code>SELECT</code></td><td>1–12, 18</td></tr>
<tr><td>เพิ่ม แก้ ลบข้อมูล</td><td><code>INSERT</code> <code>UPDATE</code> <code>DELETE</code></td><td>13–14</td></tr>
<tr><td>สร้างตาราง และกฎของข้อมูล</td><td><code>CREATE TABLE</code></td><td>15</td></tr>
<tr><td>ทำให้ค้นเร็วขึ้น</td><td><code>CREATE INDEX</code></td><td>16</td></tr>
<tr><td>แก้หลายอย่างให้เป็นงานเดียว</td><td><code>BEGIN</code> <code>COMMIT</code></td><td>17</td></tr></table>
<h2>SQL ที่นี่คือ SQL แบบไหน</h2>
<p>ฐานข้อมูลมีหลายยี่ห้อ เช่น SQLite, MySQL, PostgreSQL, SQL Server ทุกตัวพูด SQL เหมือนกันเกือบทั้งหมด ต่างกันแค่รายละเอียดเล็กน้อย บทเรียนนี้ใช้ <b>phai-sql</b> ซึ่งอ่านเขียนไฟล์แบบเดียวกับ <b>SQLite</b> ฐานข้อมูลที่มีอยู่ในมือถือแทบทุกเครื่อง สิ่งที่เรียนที่นี่จึงใช้ได้ทันทีกับฐานข้อมูลยี่ห้ออื่นด้วย</p>
<div class="tip">ไม่ต้องติดตั้งอะไรเพิ่ม ข้อมูลฝึกหัดอยู่ในเครื่องคุณแล้ว ลองผิดได้เต็มที่ กด "ทำข้อมูลฝึกหัดใหม่" เมื่อไหร่ ข้อมูลก็กลับเป็นเหมือนเดิม</div>"#
    } else {
        r#"<h1>What SQL is</h1>
<p class="lead">The language for asking a database for data and changing it - it reads almost like an English sentence.</p>
<h2>What a database is</h2>
<p>A shop, a school, a hospital, an app on a phone: each has data to keep - customers, products, orders, marks. A <b>database</b> keeps it in order, finds it fast, and does not lose it even if the power goes out halfway.</p>
<p>The most common kind keeps its data in <b>tables</b>, much like a sheet in Excel:</p>
<table><tr><th>id</th><th>name</th><th>city</th></tr><tr><td>1</td><td>Somchai Jaidee</td><td>Bangkok</td></tr><tr><td>2</td><td>Malee Srisuk</td><td>Chiang Mai</td></tr></table>
<ul><li>A <b>column</b> is one kind of value: name, city.</li><li>A <b>row</b> is one thing: one customer.</li><li>Each row has its own value no other row has (here <code>id</code>): its <b>primary key</b>.</li></ul>
<h2>And SQL?</h2>
<p><b>SQL</b> (say "S-Q-L" or "sequel"), Structured Query Language, is how you talk to a database. You say what you want, and the database works out the fastest way to get it:</p>
<pre><code>SELECT name FROM customer WHERE city = 'Bangkok';</code></pre>
<p>It reads as it sounds: "select name from customer where city is Bangkok". You say <i>what</i>, not <i>how</i>.</p>
<h2>What SQL does</h2>
<table><tr><th>Job</th><th>Statement</th><th>Lessons</th></tr>
<tr><td>Read, find, sort, sum up</td><td><code>SELECT</code></td><td>1–12, 18</td></tr>
<tr><td>Add, change, remove</td><td><code>INSERT</code> <code>UPDATE</code> <code>DELETE</code></td><td>13–14</td></tr>
<tr><td>Make tables and their rules</td><td><code>CREATE TABLE</code></td><td>15</td></tr>
<tr><td>Find faster</td><td><code>CREATE INDEX</code></td><td>16</td></tr>
<tr><td>Several changes as one</td><td><code>BEGIN</code> <code>COMMIT</code></td><td>17</td></tr></table>
<h2>Which SQL this is</h2>
<p>There are many databases - SQLite, MySQL, PostgreSQL, SQL Server - and they all speak nearly the same SQL. These lessons run on <b>phai-sql</b>, which reads and writes the same files as <b>SQLite</b>, the database inside nearly every phone. What you learn here works on the others too.</p>
<div class="tip">Nothing to install: the practice data is already on your computer. Make all the mistakes you like - Reset Practice Data puts it back as it was.</div>"#
    };
    let window_picture = if thai { "lessons-window-th.png" } else { "lessons-window-en.png" };
    let start = {
        if thai {
            format!(
                r#"<h1>เริ่มจากตรงไหน</h1>
<p class="lead">หน้าต่างบทเรียนทำงานอย่างไร และเรียนทีละขั้นแบบไหนให้ได้ผล</p>
<h2>หน้าต่างบทเรียน</h2>
<img class="shot" src="{window_picture}" alt="">
<p class="caption">หน้าต่างบทเรียน SQL: รายชื่อบทอยู่ซ้าย เนื้อหาอยู่ขวา ข้างล่างคือกล่อง SQL ปุ่มต่าง ๆ และผลลัพธ์</p>
<ol>
<li><b>อ่านบทเรียน</b> ทางขวาบน ทุกบทมีตัวอย่าง กด <b>▶ ลองเลย</b> ที่ตัวอย่าง SQL จะลงไปในกล่องข้างล่างและรันให้ทันที</li>
<li><b>ดูผลลัพธ์</b> ในตารางข้างล่าง และข้อความบอกว่าได้กี่แถว ใช้เวลาเท่าไร</li>
<li><b>ลองแก้</b> SQL ในกล่องเอง แล้วกด <b>รัน</b> (<kbd>F5</kbd>) ผิดก็ไม่เป็นไร ข้อความจะบอกว่าผิดตรงไหน</li>
<li><b>ทำแบบฝึกหัด</b> ท้ายบท เขียนคำตอบในกล่อง แล้วกด <b>ตรวจคำตอบ</b> (<kbd>F6</kbd>) โปรแกรมจะรันคำตอบของคุณกับเฉลยบนข้อมูลชุดใหม่แล้วเทียบผล ถ้าไม่ตรงจะบอกเหตุผล เช่น จำนวนแถวไม่เท่า หรือแถวไหนต่าง</li>
<li>ติดจริง ๆ กด <b>ดูเฉลย</b> ได้ (เขียนแบบอื่นที่ได้ผลเหมือนกันก็ถือว่าถูก) แล้วไป <b>บทถัดไป</b></li>
</ol>
<h2>ปุ่มอื่น ๆ</h2>
<table><tr><th>ปุ่ม</th><th>ทำอะไร</th></tr>
<tr><td>แผนการรัน (<kbd>Ctrl+L</kbd>)</td><td>ดูว่าฐานข้อมูลจะหาข้อมูลอย่างไรโดยไม่รัน (บทที่ 16)</td></tr>
<tr><td>ตัวอย่าง</td><td>ใส่ตัวอย่างของบทกลับลงในกล่อง</td></tr>
<tr><td>Open in a Query</td><td>เปิด SQL ในหน้าต่าง Query เต็ม ๆ บนข้อมูลฝึกหัด</td></tr>
<tr><td>ทำข้อมูลฝึกหัดใหม่</td><td>ทำข้อมูลให้เหมือนตอนเริ่ม (สิ่งที่แก้ด้วยการรันจะหายไป)</td></tr></table>
<h2>เรียนอย่างไรให้ได้ผล</h2>
<ul><li>เรียนตามลำดับ แต่ละบทใช้ของบทก่อนหน้า</li><li>พิมพ์เองดีกว่าคัดลอก มือจะจำได้</li><li>ลองเปลี่ยนตัวเลข ชื่อคอลัมน์ เงื่อนไข แล้วเดาก่อนกดรันว่าจะได้อะไร</li><li>โปรแกรมจำว่าเรียนถึงบทไหน เปิดครั้งหน้าจะต่อจากที่ค้างไว้</li></ul>
<h2>ข้อมูลฝึกหัดในหน้าต่างอื่นของโปรแกรม</h2>
<p>ข้อมูลฝึกหัดเป็นไฟล์ฐานข้อมูลธรรมดา (<code>lessons\practice.phdb</code> ในโฟลเดอร์ตั้งค่า <code>%APPDATA%\Phai Database Studio</code>) เปิดในหน้าต่างหลักได้ด้วย ไฟล์ &gt; เพิ่มการเชื่อมต่อ แล้วเลือกไฟล์นั้น จะได้ใช้เครื่องมือทั้งหมดของ Phai Database Studio กับข้อมูลชุดเดียวกับบทเรียน</p>
{main}
{sql}
{query}
<div class="try-box"><b>เริ่มเลย:</b> ไปหน้าถัดไปเพื่อรู้จักข้อมูลร้านค้าฝึกหัดก่อน แล้วค่อยเข้าบทที่ 1</div>"#,
                main = picture(true, "main", Words { en: "", th: "หน้าต่างหลัก: Explorer ทางซ้ายแสดงฐานข้อมูลและตาราง แท็บต่าง ๆ ทางขวา (เรียกดู โครงสร้าง SQL ค้นหา ...) ทำงานกับตารางที่เลือก" }),
                sql = picture(true, "sql-tab", Words { en: "", th: "แท็บ SQL: เขียนคำสั่งเอง กด 'รัน' ผลลัพธ์อยู่ข้างล่าง ข้อความบอกว่าแต่ละคำสั่งทำอะไร" }),
                query = picture(true, "query", Words { en: "", th: "หน้าต่าง Query (ไฟล์ > Query ใหม่, Ctrl+Q): เขียนคำสั่งยาว ๆ หลายคำสั่ง บันทึกเป็นไฟล์ .sql ได้" }),
            )
        } else {
            format!(
                r#"<h1>Where to start</h1>
<p class="lead">How the Lessons window works, and a way through the lessons that works.</p>
<h2>The Lessons window</h2>
<img class="shot" src="{window_picture}" alt="">
<p class="caption">The SQL Lessons window: the lessons on the left, the lesson on the right, and below it the SQL box, the buttons and what came out.</p>
<ol>
<li><b>Read the lesson</b> at the top right. Every lesson has examples: press <b>▶ Try it</b> on one and its SQL goes into the box below and runs.</li>
<li><b>See what came out</b> in the grid below, and how many rows, in how long.</li>
<li><b>Change it</b> yourself in the box and press <b>Run</b> (<kbd>F5</kbd>). A mistake does no harm: the message says what is wrong.</li>
<li><b>Do the exercise</b> at the end: write your answer in the box and press <b>Check My Answer</b> (<kbd>F6</kbd>). Your SQL and the answer each run on a fresh copy of the data and are compared; if they differ you are told how - a different number of rows, or which row.</li>
<li>Stuck? <b>Show Answer</b> gives one right answer (another way to the same rows is right too). Then <b>Next</b>.</li>
</ol>
<h2>The other buttons</h2>
<table><tr><th>Button</th><th>What it does</th></tr>
<tr><td>Plan (<kbd>Ctrl+L</kbd>)</td><td>How the database will find the rows, without running it (lesson 16)</td></tr>
<tr><td>Example</td><td>The lesson's example back in the box</td></tr>
<tr><td>Open in a Query</td><td>The SQL in a full Query window, on the practice data</td></tr>
<tr><td>Reset Practice Data</td><td>The data as it starts again (what you changed with Run is gone)</td></tr></table>
<h2>How to learn well</h2>
<ul><li>Go in order: each lesson uses the ones before.</li><li>Type rather than copy: your hands remember.</li><li>Change a number, a column, a condition - and guess what will come out before you press Run.</li><li>The program remembers the lesson you reached and opens there next time.</li></ul>
<h2>The practice data in the program's other windows</h2>
<p>The practice data is an ordinary database file (<code>lessons\practice.phdb</code> in the settings folder, <code>%APPDATA%\Phai Database Studio</code>). Open it in the main window with File &gt; Add Connection and that file, and every tool of Phai Database Studio works on the same data as the lessons.</p>
{main}
{sql}
{query}
<div class="try-box"><b>Start:</b> the next page shows the practice shop's data; then lesson 1.</div>"#,
                main = picture(false, "main", Words { en: "The main window: the Explorer on the left with the databases and their tables; the tabs on the right (Browse, Structure, SQL, Search ...) work on the table chosen.", th: "" }),
                sql = picture(false, "sql-tab", Words { en: "The SQL tab: write a statement, press Go, the rows come under it and Messages say what each statement did.", th: "" }),
                query = picture(false, "query", Words { en: "A Query window (File > New Query, Ctrl+Q): longer scripts of many statements, saved as .sql files.", th: "" }),
            )
        }
    };
    // The practice data: its diagram, each table's columns and rows.
    let mut data = String::new();
    let _ = writeln!(data, "<h1>{}</h1>", tr(thai, "The practice shop", "ข้อมูลร้านค้าฝึกหัด"));
    let _ = writeln!(data, "<p class=\"lead\">{}</p>", tr(thai, "A small shop's data - five tables - that every lesson runs on.", "ข้อมูลร้านค้าเล็ก ๆ 5 ตาราง ที่ทุกบทเรียนใช้"));
    let _ = writeln!(data, "<h2>{}</h2>", tr(thai, "How the tables join", "ตารางเชื่อมกันอย่างไร"));
    let _ = writeln!(data, "<img class=\"shot\" src=\"practice-diagram.png\" alt=\"\">");
    let _ = writeln!(
        data,
        "<p class=\"caption\">{}</p>",
        tr(
            thai,
            "Drawn by Phai Database Studio's Database Diagram. A line joins a column that keeps another table's id (product.category_id, orders.customer_id, order_item.order_id and product_id) to that table.",
            "วาดโดยแผนภาพฐานข้อมูลของ Phai Database Studio เส้นเชื่อมคอลัมน์ที่เก็บรหัสของอีกตาราง (product.category_id, orders.customer_id, order_item.order_id และ product_id) ไปยังตารางนั้น"
        )
    );
    let about: [(&str, Words); 5] = [
        ("category", Words { en: "The kinds of product: Drinks, Bakery, Snacks, Stationery.", th: "หมวดสินค้า: Drinks (เครื่องดื่ม), Bakery (เบเกอรี่), Snacks (ขนม), Stationery (เครื่องเขียน)" }),
        ("product", Words { en: "What the shop sells: its name, category, price in baht and how many are in stock (0: none left).", th: "สินค้าที่ร้านขาย: ชื่อ หมวด ราคา (บาท) และจำนวนในสต็อก (0 คือหมด)" }),
        ("customer", Words { en: "The shop's customers: name, city, phone (NULL when not known) and the day they joined.", th: "ลูกค้าของร้าน: ชื่อ เมือง เบอร์โทร (NULL คือไม่รู้) และวันที่สมัคร" }),
        ("orders", Words { en: "Each order: who placed it, the day and its status - paid, shipped or cancelled.", th: "ใบสั่งซื้อแต่ละใบ: ใครสั่ง วันที่ และสถานะ paid (จ่ายแล้ว), shipped (ส่งแล้ว) หรือ cancelled (ยกเลิก)" }),
        ("order_item", Words { en: "What was in each order: the product, how many and the price it was sold at.", th: "ของในใบสั่งซื้อแต่ละใบ: สินค้า จำนวน และราคาที่ขายจริง" }),
    ];
    let _ = lessons::make(practice);
    let c = lessons::conn(practice);
    for (name, what) in about {
        let _ = writeln!(data, "<h2><code>{name}</code></h2><p>{}</p>", esc(if thai { what.th } else { what.en }));
        if let Ok(g) = c.query(None, &format!("SELECT * FROM {name}")) {
            data.push_str(&table(thai, &Grid { rows: g.rows.clone(), ..g }));
        }
    }
    let _ = writeln!(data, "<p class=\"more\">{}</p>", tr(thai, "The tables are made by this SQL (each statement is a lesson of its own later):", "ตารางทั้งหมดสร้างด้วย SQL ข้างล่างนี้ (แต่ละคำสั่งจะได้เรียนในบทต่อ ๆ ไป):"));
    let create: String = lessons::PRACTICE_SQL.split("INSERT INTO").next().unwrap_or("").trim().to_string();
    let _ = writeln!(data, "<pre><code>{}</code></pre>", esc(&create));
    vec![
        Page { file: "index.html".into(), title: tr(thai, "What SQL is", "SQL คืออะไร").into(), body: what.to_string() },
        Page { file: "start.html".into(), title: tr(thai, "Where to start", "เริ่มจากตรงไหน").into(), body: start },
        Page { file: "practice-data.html".into(), title: tr(thai, "The practice shop", "ข้อมูลร้านค้าฝึกหัด").into(), body: data },
    ]
}

/// The guide made in `dir` in the language now; where its first page is.
pub fn build(dir: &Path) -> Result<PathBuf, String> {
    build_in(dir, phai_ui::text::is_thai())
}

/// The guide made in `dir`, in Thai or in English.
pub fn build_in(dir: &Path, thai: bool) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let practice = std::env::temp_dir().join(format!("phai-dbstudio-guide-{}.phdb", std::process::id()));
    let mut pages = story(thai, &practice);
    for (i, l) in LESSONS.iter().enumerate() {
        let mut body = String::new();
        let _ = writeln!(body, "<h1>{}</h1>", esc(l.title.now_in(thai)));
        body.push_str(&paragraphs(l.text.now_in(thai)));
        let _ = writeln!(body, "<h2>{}</h2>", tr(thai, "Example", "ตัวอย่าง"));
        body.push_str(&example(thai, l.example));
        body.push_str(&result_of(thai, &practice, l.example));
        let shots = lesson_pictures(i);
        if !shots.is_empty() {
            let _ = writeln!(body, "<h2>{}</h2>", tr(thai, "In Phai Database Studio", "ใน Phai Database Studio"));
            for (name, caption) in shots {
                body.push_str(&picture(thai, name, caption));
            }
        }
        let _ = writeln!(
            body,
            "<div class=\"try-box\"><b>{}</b> {}<br><span class=\"more\">{}</span></div>",
            tr(thai, "Exercise:", "แบบฝึกหัด:"),
            esc(l.exercise.now_in(thai)),
            tr(thai, "Write your answer in the SQL box below and press Check My Answer (F6).", "เขียนคำตอบในกล่อง SQL ข้างล่าง แล้วกด ตรวจคำตอบ (F6)")
        );
        pages.push(Page { file: lesson_file(i), title: l.title.now_in(thai).to_string(), body });
    }
    crate::engine::forget(&practice.to_string_lossy());
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut p = practice.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
    for i in 0..pages.len() {
        let prev = (i > 0).then(|| &pages[i - 1]);
        let next = pages.get(i + 1);
        let pager = format!(
            "<div class=\"pager\">{}{}</div>",
            prev.map(|p| format!("<a href=\"{}\">← {}</a>", p.file, esc(&p.title))).unwrap_or_else(|| "<span></span>".into()),
            next.map(|p| format!("<a href=\"{}\">{} →</a>", p.file, esc(&p.title))).unwrap_or_default()
        );
        let html = format!(
            "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{} - {}</title>\n<link rel=\"stylesheet\" href=\"guide.css\">\n</head>\n<body>\n<div class=\"layout\">\n{}\n<main>\n{}\n{}\n</main>\n</div>\n<script src=\"guide.js\"></script>\n</body>\n</html>\n",
            if thai { "th" } else { "en" },
            esc(&pages[i].title),
            tr(thai, "SQL Lessons", "บทเรียน SQL"),
            nav(thai, &pages, i),
            pages[i].body,
            pager
        );
        std::fs::write(dir.join(&pages[i].file), html).map_err(|e| e.to_string())?;
    }
    std::fs::write(dir.join("guide.css"), CSS).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("guide.js"), SCRIPT).map_err(|e| e.to_string())?;
    for (name, bytes) in PICTURES {
        std::fs::write(dir.join(name), bytes).map_err(|e| e.to_string())?;
    }
    diagram_picture(&dir.join("practice-diagram.png"))?;
    Ok(dir.join("index.html"))
}

/// The practice data's diagram drawn as Database Diagram draws it, into a PNG.
fn diagram_picture(path: &Path) -> Result<(), String> {
    let p = std::env::temp_dir().join(format!("phai-dbstudio-guide-diagram-{}.phdb", std::process::id()));
    lessons::make(&p)?;
    let mut d = crate::diagram::Diagram::read(&lessons::conn(&p), "main")?;
    crate::engine::forget(&p.to_string_lossy());
    let _ = std::fs::remove_file(&p);
    phai_ui::paint::picture(None, 1, 1, "#ffffff", |e| d.measure(|t, bold| if bold { e.text_size_bold(t) } else { e.text_size(t) }));
    d.arrange();
    let (w, h) = d.extent();
    let back = crate::diagram::Palette::now().back;
    let px = phai_ui::paint::picture(None, w, h, &back, |e| d.draw(e, 0, 0, None));
    phai_ui::shot::save_png(path, &px, w as u32, h as u32).map_err(|e| e.to_string())
}

/// Where the guide is made: `lessons\guide` beside the settings.
pub fn folder() -> PathBuf {
    crate::saved::folder().join("lessons").join("guide")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guide made in both languages: every page there, each lesson's example with a Try it
    /// button and the rows it gives, the practice data's tables and diagram, the pictures.
    #[test]
    fn the_guide_is_made_in_both_languages() {
        crate::engine::install();
        for thai in [false, true] {
            let dir = std::env::temp_dir().join(format!("phai-dbstudio-guide-test-{}-{thai}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let first = build_in(&dir, thai).unwrap();
            assert!(first.ends_with("index.html"));
            for f in ["start.html", "practice-data.html", "guide.css", "guide.js", "practice-diagram.png", "lessons-window-en.png", "lessons-window-th.png", "main-th.png", "plan-en.png", "edit-rows-th.png"] {
                assert!(dir.join(f).is_file(), "{f}");
            }
            let one = std::fs::read_to_string(dir.join(lesson_file(0))).unwrap();
            assert!(one.contains("class=\"try\" data-sql=\"SELECT name, city FROM customer;\""), "{one}");
            assert!(one.contains("<td>Somchai Jaidee</td>"), "the rows the example gives");
            assert!(one.contains(if thai { "ลองเลย" } else { "Try it" }));
            let data = std::fs::read_to_string(dir.join("practice-data.html")).unwrap();
            assert!(data.contains("<td>Cheesecake</td>") && data.contains("CREATE TABLE order_item"));
            let lang = if thai { "th" } else { "en" };
            let start = std::fs::read_to_string(dir.join("start.html")).unwrap();
            for shot in ["lessons-window", "main", "sql-tab", "query"] {
                assert!(start.contains(&format!("src=\"{shot}-{lang}.png\"")), "{shot} in Where to start");
            }
            assert!(std::fs::read_to_string(dir.join(lesson_file(15))).unwrap().contains(&format!("src=\"plan-{lang}.png\"")));
            let fifteen = std::fs::read_to_string(dir.join(lesson_file(14))).unwrap();
            assert!(fifteen.contains(&format!("src=\"structure-{lang}.png\"")));
            assert!(fifteen.contains("UNIQUE constraint failed"), "lesson 15's example stops, and says why");
            assert!(std::fs::read_to_string(dir.join(lesson_file(17))).unwrap().contains("class=\"pager\""));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
