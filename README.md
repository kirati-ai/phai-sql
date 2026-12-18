<p align="center">
  <img src="docs/brand/phai-sql-mark.svg" alt="Phai SQL" width="112" height="112">
</p>

<h1 align="center">Phai SQL</h1>

<p align="center">
  <b>ฐานข้อมูลของ Phai เขียนด้วย Rust ล้วน</b><br>
  ไฟล์ <code>.phdb</code> คือไฟล์ SQLite 3 ทุกไบต์ · <b>Rust เร็วกว่า C: เร็วกว่า SQLite และ MySQL ในงานส่วนใหญ่</b> · <b>เข้ารหัสแล้ว ขโมยไฟล์ไปก็อ่านไม่ได้</b> · ปลอดภัยเมื่อให้ AI อ่าน · เรียงภาษาไทยถูก
</p>

<p align="center">
  <a href="https://phai-sql.monrak.net/"><b>phai-sql.monrak.net</b></a> ·
  <a href="#ภาษาไทย">ภาษาไทย</a> ·
  <a href="#english">English</a> ·
  <a href="CHANGELOG.md"><b>มีอะไรใหม่ · What's new</b></a> ·
  <a href="https://phai-sql.monrak.net/learn/th/index.html">เรียน SQL (คู่มือภาษาไทย)</a> ·
  <a href="https://phai-sql.monrak.net/learn/en/index.html">Learn SQL (guide)</a>
</p>

<p align="center">
  <code>Rust ล้วน</code>
  <code>ไฟล์ SQLite 3</code>
  <code>sqllogictest 622/622</code>
  <code>Rust เร็วกว่า C</code>
  <code>SQLCipher 4</code>
  <code>MySQL protocol</code>
  <code>ใบอนุญาตไผ่ 1.1</code>
</p>

---

## ภาษาไทย

### Phai SQL คืออะไร

Phai SQL คือเครื่องฐานข้อมูล (database engine) ของ **Phai (ไผ่)** เขียนด้วยภาษา Rust ทั้งหมด
ตามข้อกำหนดที่เผยแพร่ของรูปแบบไฟล์ SQLite ไม่ได้ห่อหรือเรียกโค้ดของใคร

- **ไฟล์เปิดได้ทุกที่:** ไฟล์ที่ Phai SQL เขียน คือไฟล์ SQLite 3 ที่ถูกต้องทุกไบต์ โปรแกรมไหนเปิด
  ไฟล์ SQLite ได้ ก็เปิดไฟล์ของ Phai SQL ได้ และ Phai SQL ก็เปิดไฟล์ SQLite ของคนอื่นได้
  เลิกใช้ Phai SQL เมื่อไร ข้อมูลก็ยังอยู่ครบ ไม่ถูกผูกมัด
- **ข้อมูลอยู่ในเครื่องของคุณ:** ทำงานได้โดยไม่ต้องต่อเน็ต ไม่พึ่งบริการของใคร
- **ให้เป็นวิทยาทาน:** ใช้ฟรี ซอร์สโค้ดเปิดให้อ่านและเรียนได้ฟรี ของที่สร้างด้วยมันเป็นของคุณ ขายได้ การแก้ตัว Phai SQL แล้ว compile หรือแจกฉบับที่แก้ ต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม ฉบับที่ไผ่ปล่อยเอง แจกต่อได้ฟรีโดยไม่แก้ (ใบอนุญาตไผ่ 1.1)

### มีอะไรบ้าง

| | |
|---|---|
| **SQL** | SELECT ทุกแบบ, JOIN ทุกชนิด, subquery, `WITH` และ `WITH RECURSIVE`, window function, UPSERT, `RETURNING`, view, trigger, generated column, ตาราง `STRICT`, JSON และ JSON5, ฟังก์ชันวันที่ (รวม `timediff`) และ `printf`, `ANALYZE` (`sqlite_stat1`, `sqlite_stat4` เหมือน SQLite) |
| **การเขียน** | transaction, savepoint, โหมด rollback journal และ WAL, อ่านพร้อมกันหลายคนกับเขียนทีละคน, ใช้ไฟล์เดียวกับโปรแกรม SQLite อื่นพร้อมกันได้ (lock แบบเดียวกัน), สำรองไฟล์ขณะใช้งาน (`backup_to`) และคืนข้อมูลจาก backup ขณะไฟล์เปิดอยู่ (`restore_from`) |
| **การเข้ารหัส** | รูปแบบเดียวกับ SQLCipher 4 (AES-256, HMAC-SHA512), รหัสผ่านแยกต่อคน (key slot), recovery key, เปลี่ยนกุญแจได้ (cryptography จาก RustCrypto) |
| **ให้ AI ใช้อย่างปลอดภัย** | connection ของ AI อ่านอย่างเดียว, คอลัมน์ส่วนตัวถูก mask (`081*****78`) และใช้เดาค่าไม่ได้, จำกัดแถวและเวลาต่อคำสั่ง, safe mode, audit log, ทำสำเนาเพื่อแชร์ที่ mask แล้ว |
| **ภาษาไทย** | `COLLATE THAI` เรียงตามพจนานุกรม (สระหน้าเรียงตามพยัญชนะที่ตามมา) ใช้ใน query |
| **vector สำหรับ AI** | เก็บ embedding เป็น BLOB ในตารางธรรมดา (ไฟล์ยังเป็นของ SQLite), `vec_distance_cosine`, `vec_distance_l2`, `vec_dot` และอื่นๆ, ค้นแถวที่ใกล้ที่สุดได้ โดยข้อมูลลับยังถูกบังเมื่อ AI เป็นคนค้น |
| **เซิร์ฟเวอร์** | `phai-sql-server` พูดโปรโตคอลของ MySQL: ใช้กับ `mysql`, `mysqldump`, PHP (mysqli, PDO) และ phpMyAdmin ได้, ผู้ใช้และสิทธิ์รายคน, TLS ทุกระบบ (rustls กับ RustCrypto), Windows และ Linux (ยังเป็นรุ่นทดลอง) |

### ขโมยไฟล์ไป ก็อ่านไม่ได้

ไฟล์ที่ Phai SQL เข้ารหัส ถ้าไม่มีรหัสผ่าน จะไม่เห็นอะไรเลย ไม่ใช่แค่ไม่เห็นข้อมูล แต่ไม่เห็นแม้แต่ชื่อตาราง
ทั้งไฟล์เป็นไบต์สุ่ม (ยกเว้นค่าสุ่ม 16 ไบต์ที่หัวไฟล์ ซึ่งไม่บอกอะไรเกี่ยวกับข้อมูล)

- **ทุกหน้าเข้ารหัสด้วย AES-256** รวมหัวไฟล์และโครงสร้าง SQLite ธรรมดาเปิดแล้วได้คำตอบว่า "not a database"
- **รหัสผิดตัวเดียวก็เปิดไม่ได้:** กุญแจได้จากรหัสผ่านผ่าน PBKDF2-HMAC-SHA512 256,000 รอบ
- **แก้ไฟล์แม้ 1 bit ก็รู้:** ทุกหน้ามี HMAC-SHA512 ตรวจก่อนอ่าน หน้าที่ถูกแก้ถูกปฏิเสธ
- **ไฟล์ข้างเคียงก็ไม่รั่ว:** journal, WAL, sub-journal และไฟล์ชั่วคราวตอนเรียงข้อมูลใหญ่ (AES-256-GCM)
  เข้ารหัสทั้งหมด แถวที่ UPDATE/DELETE พักไว้อยู่ในหน่วยความจำ ไม่ลงดิสก์
- **รหัสผ่านแยกรายคน** (key slot, Argon2id), กุญแจกู้คืน, บัญชี Windows (DPAPI), เปลี่ยนกุญแจได้
- **พิสูจน์ด้วยเทสต์:** [`tests/encrypt.rs`](tests/encrypt.rs) `nothing_in_the_clear_on_disk` ค้นข้อความลับ
  ชื่อตาราง และชื่อคอลัมน์ ในไฟล์, ใน `-journal` ระหว่าง transaction ที่ยังไม่ commit และในไฟล์ชั่วคราวระหว่างเรียงข้อมูล
  ไม่พบ ส่วน [`tests/sqlcipher.rs`](tests/sqlcipher.rs) เปิดสลับกับ SQLCipher 4 ได้ทั้งสองทาง
- cryptography ทั้งหมดจาก RustCrypto ไม่ได้เขียนเอง

ข้อควรรู้: การเข้ารหัสต้องเปิดใช้ต่อไฟล์ (`Database::create_encrypted`) ไฟล์ที่ไม่ตั้งรหัสเป็นไฟล์ SQLite ธรรมดา
ใช้ได้ในโปรแกรม Rust, ใน Phai Database Studio และผ่าน `phai-sql-server` ทั้งบน Windows และ Linux (คำสั่ง `PHAI`, ข้างล่าง) ·
ลืมรหัสผ่านและไม่มีกุญแจกู้คืน ไม่มีใครเปิดได้ · ขนาดไฟล์ยังบอกได้ว่ามีข้อมูลมากแค่ไหน ·
การเข้ารหัสปกป้องไฟล์ที่ถูกขโมยไป ไม่ใช่เครื่องที่กำลังเปิดฐานข้อมูลอยู่

### ถูกต้องแค่ไหน

ทุกข้อมีหลักฐานและที่มาใน [docs/facts.md](docs/facts.md)

- **sqllogictest** ชุดทดสอบ SQL ของ SQLite: ผ่าน **622 จาก 622 ไฟล์** query 5,729,093 ข้อ ผิด 0 (รันล่าสุด 4 ธ.ค. 2569)
- **ทดสอบเทียบกับ SQLite 3.54.1 ทุกข้อ:** คำสั่งเดียวกันรันทั้งสองฝั่ง แล้วเทียบผลทุกแถว
  ข้อความ error และตัวไฟล์ และทุกไฟล์ที่ Phai SQL เขียนต้องผ่าน `PRAGMA integrity_check`
- **ทนไฟดับ:** crash test จำลองไฟดับทุกจังหวะของการเขียน (รวมเขียนได้ครึ่งหน้า) ทุกครั้งไฟล์อยู่ใน
  สภาพก่อนหรือหลัง commit
- **ไฟล์เสีย:** fuzzing ด้วย cargo-fuzz จุดที่เจอแก้หมดแล้ว ไฟล์เสียได้ error บอกว่าไฟล์เสีย
  ไม่ใช่โปรแกรมพัง (fuzz มาเป็นหลักนาทีถึงชั่วโมง ยังไม่ถึงหลายวัน)
- สิ่งที่ทำแบบ SQLite ไม่ได้ Phai SQL จะปฏิเสธพร้อมบอกเหตุผลชัดเจน (`Error::Unsupported`)
  ไม่ทำให้ต่างไปเงียบๆ

### Rust เร็วกว่า C

Phai SQL เขียนด้วย Rust วัดเทียบกับ SQLite 3.54.1 ที่เขียนด้วย C และ MySQL 8.0 ที่เขียนด้วย C++
บนเครื่องเดียวกัน ตั้งค่าเท่ากันทุกตัว (วัด 5 ธ.ค. 2569, งานเดียวกัน 100,000 แถว, ค่าดีที่สุดของแต่ละฝั่ง)

| งาน (วินาที) | Phai SQL | SQLite (C) | | Phai SQL Server | MySQL 8.0 (C++) | |
|---|---:|---:|---|---:|---:|---|
| insert ใน transaction เดียว | **0.160** | 0.201 | เร็วกว่า 1.3 เท่า | 10.59 | 9.92 | พอๆ กัน |
| commit ทีละแถว 500 ครั้ง | 0.055 | 0.053 | พอๆ กัน | **0.156** | 0.173 | เร็วกว่า 1.1–1.4 เท่า |
| ค้นด้วย id 20,000 ครั้ง | **0.059** | 0.068 | เร็วกว่า 1.2 เท่า | **1.53** | 2.13 | เร็วกว่า 1.1–2.0 เท่า |
| ค้นผ่าน index 5,000 ครั้ง | **0.022** | 0.042 | เร็วกว่า 1.9 เท่า | **0.355** | 0.637 | เร็วกว่า 1.2–2.4 เท่า |
| count, sum, avg ×5 | **0.019** | 0.037 | เร็วกว่า 1.9 เท่า | **0.023** | 0.091 | เร็วกว่า 3.8–4.2 เท่า |
| GROUP BY ×5 | **0.075** | 0.220 | เร็วกว่า 2.9 เท่า | **0.088** | 0.255 | เร็วกว่า 2.3–3.1 เท่า |
| อ่านทุกแถว | **0.029** | 0.039 | เร็วกว่า 1.3 เท่า | **0.082** | 0.104 | เร็วกว่า 1.0–1.3 เท่า |
| UPDATE ทุกแถว | **0.032** | 0.035 | เร็วกว่า 1.1 เท่า | **0.040** | 0.216 | เร็วกว่า 5.4–7.4 เท่า |
| DELETE ครึ่งตาราง | **0.060** | 0.208 | เร็วกว่า 3.5 เท่า | **0.132** | 0.229 | เร็วกว่า 1.5–1.8 เท่า |
| หน่วยความจำสูงสุด | 38.8 MB | **31.3 MB** | มากกว่า 24% | 26.5 MB | **24.9 MB** | มากกว่า 6% |

แบบฝังใช้โหมด WAL ทั้งคู่ เซิร์ฟเวอร์ต่อจาก PHP 8.2 mysqli ผ่าน TCP (MySQL buffer pool 128 MB, flush ทุก commit)
ข้อที่ยังไม่เร็วกว่า (RAM และ insert ก้อนใหญ่ผ่านเซิร์ฟเวอร์) เราจะทำให้ดีขึ้น ตาราง 10 ล้านแถว คำสั่งที่ใช้วัด
log ดิบ และข้อจำกัดทั้งหมดอยู่ใน [docs/facts.md](docs/facts.md)

### เริ่มใช้

ใน `Cargo.toml`:

```toml
[dependencies]
phai-sql = { git = "https://github.com/kirati-ai/phai-sql" }
```

```rust
use phai_sql::{Database, Value};

fn main() -> phai_sql::Result<()> {
    let db = Database::create("shop.phdb")?;
    db.execute("CREATE TABLE product(id INTEGER PRIMARY KEY, name TEXT NOT NULL, price REAL)", &[])?;
    db.execute("INSERT INTO product(name, price) VALUES (?, ?)", &[Value::Text("กาแฟ".into()), Value::Real(55.0)])?;

    let r = db.query("SELECT name, price FROM product WHERE price > ?", &[Value::Integer(50)])?;
    println!("{:?}", r.columns);
    for row in r.rows {
        println!("{row:?}");
    }
    Ok(())
}
```

ไฟล์เข้ารหัส: `Database::create_encrypted(path, &Key::Password(...))` และ
`Database::open_encrypted` ส่วนไฟล์ที่มีอยู่แล้วเปิดด้วย `Database::open` (อ่าน) หรือ
`Database::open_writable` (อ่านและเขียน)

### เซิร์ฟเวอร์

```powershell
cargo build --release --bin phai-sql-server
.\target\release\phai-sql-server D:\data --set-password admin
.\target\release\phai-sql-server D:\data --listen 127.0.0.1:3306
```

แต่ละไฟล์ `.phdb` ในโฟลเดอร์คือหนึ่งฐานข้อมูล ต่อด้วยโปรแกรมของ MySQL ได้เลย
ฟังเฉพาะเครื่องตัวเองถ้าไม่ได้บอก ถ้าจะเปิดให้เครื่องอื่นใช้ ให้ใส่ TLS (`--tls-cert` กับ `--tls-key` จากไฟล์ PEM ได้ทุกระบบ,
หรือ `--tls-pfx` บน Windows) หรือใช้ผ่าน VPN

ฐานข้อมูลเข้ารหัสผ่านเซิร์ฟเวอร์ (Windows และ Linux): `PHAI CREATE DATABASE x ENCRYPTED PASSWORD '...'`,
`PHAI UNLOCK DATABASE x PASSWORD '...'` หลังเริ่มเซิร์ฟเวอร์ทุกครั้ง หรือ `PHAI ALTER DATABASE x REMEMBER KEY`
ให้เปิดเองด้วยบัญชี Windows ของเซิร์ฟเวอร์ (เฉพาะ Windows) คำสั่งทั้งหมดใน [docs/dialect.md](docs/dialect.md)

### เรียน SQL

**[เรียน SQL กับ Phai](https://phai-sql.monrak.net/learn/th/index.html)** คู่มือ SQL ภาษาไทยและอังกฤษ ตั้งแต่ก้าวแรกจนถึง
ขั้นสูง 36 บท ด้วยข้อมูลร้านค้าเล็กๆ ร้านเดียว เป็นไฟล์ HTML เปิดในเบราว์เซอร์ได้เลยโดยไม่ต้องใช้เน็ต ทุกตัวอย่างในคู่มือรันจริงบน Phai SQL และตรวจกับ
SQLite ตอนสร้างหน้า ผลลัพธ์ที่เห็นจึงเป็นผลจริง (สร้างใหม่ด้วย
`cargo run --release --example learn`)

### ยังไม่มี

`ATTACH`, `EXPLAIN` และ `EXPLAIN QUERY PLAN` (แผนของ query ได้จาก `Database::query_plan` แทน), virtual table (FTS5, R-Tree), extension และ
อีกบางเรื่องที่เขียนไว้ใน [docs/facts.md](docs/facts.md) ทุกข้อจะได้ error ที่บอกชัดว่ายังไม่รองรับ

### ในโฟลเดอร์นี้

| ที่ | คืออะไร |
|---|---|
| `src/file/` | รูปแบบไฟล์: หน้า, B-tree, journal, WAL, การเข้ารหัส |
| `src/sql/` | SQL: ตัวแยกคำ, parser, ตัวรัน query, การแก้ข้อมูล, ฟังก์ชัน |
| `src/server/` | เซิร์ฟเวอร์ที่พูดโปรโตคอล MySQL |
| `tests/` | ทดสอบเทียบกับ SQLite ทีละเรื่อง |
| `examples/` | เครื่องมือ: ทดสอบ sqllogictest, benchmark, soak, สร้างคู่มือ |
| `docs/` | [แผนงาน](docs/blueprint.md), [ข้อเท็จจริงและตัวเลข](docs/facts.md), [คู่มือ SQL](docs/learn/) |
| `HANDOFF.md` | บันทึกงานทุกวัน ทำอะไรไปแล้ว อะไรต่อ |

### ทดสอบเอง

```powershell
cargo test --release
cargo run --release --example ask -- "CREATE TABLE t(x); INSERT INTO t VALUES(1),(2)" "SELECT sum(x) FROM t"
```

`ask` รันคำสั่งเดียวกันบน Phai SQL และ SQLite แล้วพิมพ์ผลทั้งสองฝั่ง

---

## English

### What Phai SQL is

Phai SQL is the database engine of **Phai** (ไผ่, bamboo), written entirely in Rust from the
published specification of the SQLite file format. It wraps no one else's code.

- **Files that open anywhere:** a file Phai SQL writes is a valid SQLite 3 file, byte for byte.
  Whatever opens SQLite files opens Phai SQL's, and Phai SQL opens theirs. Stop using Phai SQL
  any day and your data is still all there: no lock-in.
- **Your data stays on your machine:** it works offline and depends on no one's service.
- **Given freely (วิทยาทาน):** free to use; the source is open to read and to learn from; what you make with it is yours to sell. Changing Phai SQL and compiling or giving out the changed version needs a licence signed by Kirati Kittikhun; Phai's own releases may be passed on free, unchanged (Phai License 1.1).

### What it has

| | |
|---|---|
| **SQL** | every kind of SELECT and JOIN, subqueries, `WITH` and `WITH RECURSIVE`, window functions, UPSERT, `RETURNING`, views, triggers, generated columns, `STRICT` tables, JSON and JSON5, date functions (`timediff` too) and `printf`, `ANALYZE` (`sqlite_stat1`, `sqlite_stat4` as SQLite writes them) |
| **Writing** | transactions, savepoints, rollback-journal and WAL modes, many readers and one writer, the same file shared at once with other SQLite programs (the same locks), a backup while in use (`backup_to`) and a backup restored while the file is open (`restore_from`) |
| **Encryption** | SQLCipher 4's format (AES-256, HMAC-SHA512), a password for each person (key slots), a recovery key, re-keying (cryptography from RustCrypto) |
| **Safe for AI** | an AI's connection only reads; private columns come masked (`081*****78`) and can't be used to guess values; row and time limits per statement, safe mode, an audit log, a masked copy to share |
| **Thai** | `COLLATE THAI`: Thai dictionary order (a leading vowel sorts by the consonant after it), in queries |
| **Vectors for AI** | embeddings as BLOBs in ordinary tables (the file stays SQLite's), `vec_distance_cosine`, `vec_distance_l2`, `vec_dot` and more, nearest-neighbour search, with private columns still masked when an AI searches |
| **Server** | `phai-sql-server` speaks MySQL's protocol: works with `mysql`, `mysqldump`, PHP (mysqli, PDO) and phpMyAdmin; users and rights; TLS on every system (rustls with RustCrypto); Windows and Linux (still a preview) |

### Stolen, and still unreadable

A file Phai SQL encrypts shows nothing without its password: not the data, not even the names of its
tables. The whole file is random bytes (but for a 16-byte random salt at its start, which says
nothing about the data).

- **Every page is encrypted with AES-256**, its header and structure too; plain SQLite says "not a
  database".
- **One wrong character, no entry:** the key comes from the password through PBKDF2-HMAC-SHA512,
  256,000 rounds.
- **One changed bit is caught:** every page carries an HMAC-SHA512, checked before it is read; a
  changed page is refused.
- **Nothing leaks beside it:** the journal, the WAL, the sub-journal and a big sort's temporary
  files (AES-256-GCM) are encrypted; the rows an UPDATE or DELETE holds stay in memory.
- **A password for each person** (key slots, Argon2id), a recovery key, the Windows account (DPAPI),
  re-keying.
- **Proved by tests:** [`tests/encrypt.rs`](tests/encrypt.rs) `nothing_in_the_clear_on_disk` looks for
  the secret text, the table and the column names in the file, in the `-journal` of a transaction
  not yet committed, and in a sort's temporary files while it runs, and finds none;
  [`tests/sqlcipher.rs`](tests/sqlcipher.rs) opens files in SQLCipher 4 both ways.
- All cryptography is RustCrypto's, none of it our own.

Good to know: encryption is turned on per file (`Database::create_encrypted`); a file without a
password is a plain SQLite file. It works in Rust programs, in Phai Database Studio, and through
`phai-sql-server` on Windows and Linux (the `PHAI` statements, below). · Forget the password without a recovery key and
nobody can open the file. · The file's size still shows roughly how much it holds. · Encryption
protects a file that is taken away, not a computer while the database is open on it.

### How correct it is

Every point has its evidence and source in [docs/facts.md](docs/facts.md) (in Thai).

- **sqllogictest**, SQLite's SQL test corpus: **622 of 622 files** pass, 5,729,093 queries, 0 wrong (last run 4 December 2026).
- **Tested against SQLite 3.54.1, statement by statement:** the same statements run on both, and
  every row, error message and the file itself are compared; every file Phai SQL writes must pass
  `PRAGMA integrity_check`.
- **Power cuts:** the crash test cuts the power at every step of a write (half-written pages too);
  each time the file is as it was before the commit or after it.
- **Damaged files:** fuzzed with cargo-fuzz and every finding fixed: a damaged file gets an error
  saying so, not a crash (fuzzed for minutes to an hour so far, not for days).
- What it can't do exactly as SQLite does, it refuses with a clear error (`Error::Unsupported`);
  it never quietly does it differently.

### Rust faster than C

Phai SQL is written in Rust. Measured against SQLite 3.54.1, written in C, and MySQL 8.0, written
in C++, on one machine, every engine set up alike (5 December 2026; the same work on 100,000 rows;
the best of each side):

| Task (seconds) | Phai SQL | SQLite (C) | | Phai SQL Server | MySQL 8.0 (C++) | |
|---|---:|---:|---|---:|---:|---|
| Insert in one transaction | **0.160** | 0.201 | 1.3× faster | 10.59 | 9.92 | about even |
| 500 single-row commits | 0.055 | 0.053 | about even | **0.156** | 0.173 | 1.1–1.4× faster |
| 20,000 lookups by id | **0.059** | 0.068 | 1.2× faster | **1.53** | 2.13 | 1.1–2.0× faster |
| 5,000 lookups by index | **0.022** | 0.042 | 1.9× faster | **0.355** | 0.637 | 1.2–2.4× faster |
| count, sum, avg ×5 | **0.019** | 0.037 | 1.9× faster | **0.023** | 0.091 | 3.8–4.2× faster |
| GROUP BY ×5 | **0.075** | 0.220 | 2.9× faster | **0.088** | 0.255 | 2.3–3.1× faster |
| Read every row | **0.029** | 0.039 | 1.3× faster | **0.082** | 0.104 | 1.0–1.3× faster |
| UPDATE every row | **0.032** | 0.035 | 1.1× faster | **0.040** | 0.216 | 5.4–7.4× faster |
| DELETE half | **0.060** | 0.208 | 3.5× faster | **0.132** | 0.229 | 1.5–1.8× faster |
| Peak memory | 38.8 MB | **31.3 MB** | 24% more | 26.5 MB | **24.9 MB** | 6% more |

Embedded: WAL mode on both sides. Server: PHP 8.2 mysqli over TCP (MySQL's 128 MB buffer pool,
every commit flushed). Where it is not ahead yet (RAM, a big insert through the server), we will
make it better. The 10-million-row tables, the commands, the raw logs and every limit are in
[docs/facts.md](docs/facts.md).

### Getting started

In `Cargo.toml`:

```toml
[dependencies]
phai-sql = { git = "https://github.com/kirati-ai/phai-sql" }
```

```rust
use phai_sql::{Database, Value};

fn main() -> phai_sql::Result<()> {
    let db = Database::create("shop.phdb")?;
    db.execute("CREATE TABLE product(id INTEGER PRIMARY KEY, name TEXT NOT NULL, price REAL)", &[])?;
    db.execute("INSERT INTO product(name, price) VALUES (?, ?)", &[Value::Text("Coffee".into()), Value::Real(55.0)])?;

    let r = db.query("SELECT name, price FROM product WHERE price > ?", &[Value::Integer(50)])?;
    println!("{:?}", r.columns);
    for row in r.rows {
        println!("{row:?}");
    }
    Ok(())
}
```

Encrypted files: `Database::create_encrypted(path, &Key::Password(...))` and
`Database::open_encrypted`. An existing file opens with `Database::open` (to read) or
`Database::open_writable` (to read and write).

### The server

```powershell
cargo build --release --bin phai-sql-server
.\target\release\phai-sql-server D:\data --set-password admin
.\target\release\phai-sql-server D:\data --listen 127.0.0.1:3306
```

Each `.phdb` file in the folder is a database; MySQL's own programs connect to it as they are.
It listens on this computer only unless told otherwise: to open it to others, give it TLS
(`--tls-cert` and `--tls-key`, PEM files, on every system; or `--tls-pfx` on Windows) or reach it
over a VPN.

Encrypted databases through the server (Windows and Linux): `PHAI CREATE DATABASE x ENCRYPTED PASSWORD '...'`,
`PHAI UNLOCK DATABASE x PASSWORD '...'` after each start, or `PHAI ALTER DATABASE x REMEMBER KEY` to
have it open on its own under the server's Windows account (Windows only); every statement in
[docs/dialect.md](docs/dialect.md).

### Learn SQL

**[Learn SQL with Phai](https://phai-sql.monrak.net/learn/en/index.html)**: an SQL guide in Thai and English from the
first step to the advanced, 36 chapters on one small shop's data, as HTML pages that open in a
browser with no internet. Every example in it was run on
Phai SQL and checked against SQLite when the pages were made, so every result shown is real
(build it again with `cargo run --release --example learn`).

### Not there yet

`ATTACH`, `EXPLAIN` and `EXPLAIN QUERY PLAN` (a query's plan comes from `Database::query_plan` instead), virtual tables (FTS5, R-Tree), extensions, and a few
more listed in [docs/facts.md](docs/facts.md). Each gives an error that says plainly it isn't
supported yet.

### In this folder

| Where | What |
|---|---|
| `src/file/` | the file format: pages, B-trees, journal, WAL, encryption |
| `src/sql/` | SQL: tokenizer, parser, query engine, data changes, functions |
| `src/server/` | the server that speaks MySQL's protocol |
| `tests/` | tests against SQLite, subject by subject |
| `examples/` | tools: the sqllogictest runner, benchmarks, the soak, the guide's builder |
| `docs/` | [the plan](docs/blueprint.md), [facts and numbers](docs/facts.md), [the SQL guide](docs/learn/) |
| `HANDOFF.md` | the work log, day by day: what is done and what comes next |

### Try it yourself

```powershell
cargo test --release
cargo run --release --example ask -- "CREATE TABLE t(x); INSERT INTO t VALUES(1),(2)" "SELECT sum(x) FROM t"
```

`ask` runs the same statement on Phai SQL and on SQLite and prints both answers.

---

<p align="center">
  <sub>Phai (ไผ่) · Monrak Net · ใบอนุญาตไผ่ 1.1 · Phai License 1.1, as every Phai project: see <a href="LICENSE">LICENSE</a>; releases up to 0.1.0 preview 2 came under MIT, those of 2026-12-17 under the Phai License 1.0 (<a href="NOTICE">NOTICE</a>)</sub>
</p>
