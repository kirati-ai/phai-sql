<p align="center">
  <img src="docs/brand/phai-sql-mark.svg" alt="Phai SQL" width="112" height="112">
</p>

<h1 align="center">Phai SQL</h1>

<p align="center">
  <b>ฐานข้อมูลของ Phai เขียนด้วย Rust ล้วน</b><br>
  ไฟล์ <code>.phdb</code> คือไฟล์ SQLite 3 ทุกไบต์ · เข้ารหัสได้ในตัว · ปลอดภัยเมื่อให้ AI อ่าน · เรียงภาษาไทยถูก
</p>

<p align="center">
  <a href="https://phai-sql.monrak.net/"><b>phai-sql.monrak.net</b></a> ·
  <a href="#ภาษาไทย">ภาษาไทย</a> ·
  <a href="#english">English</a> ·
  <a href="https://phai-sql.monrak.net/learn/th/index.html">เรียน SQL (คู่มือภาษาไทย)</a> ·
  <a href="https://phai-sql.monrak.net/learn/en/index.html">Learn SQL (guide)</a>
</p>

<p align="center">
  <code>Rust ล้วน</code>
  <code>ไฟล์ SQLite 3</code>
  <code>sqllogictest 622/622</code>
  <code>SQLCipher 4</code>
  <code>MySQL protocol</code>
  <code>MIT</code>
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
- **ให้เป็นวิทยาทาน:** ใช้ฟรี เรียนจากโค้ดได้ และต่อยอดได้ (MIT)

### มีอะไรบ้าง

| | |
|---|---|
| **SQL** | SELECT ทุกแบบ, JOIN ทุกชนิด, subquery, `WITH` และ `WITH RECURSIVE`, window function, UPSERT, `RETURNING`, view, trigger, generated column, ตาราง `STRICT`, JSON และ JSON5, ฟังก์ชันวันที่ (รวม `timediff`) และ `printf`, `ANALYZE` (`sqlite_stat1`, `sqlite_stat4` เหมือน SQLite) |
| **การเขียน** | transaction, savepoint, โหมด rollback journal และ WAL, อ่านพร้อมกันหลายคนกับเขียนทีละคน, ใช้ไฟล์เดียวกับโปรแกรม SQLite อื่นพร้อมกันได้ (lock แบบเดียวกัน) |
| **การเข้ารหัส** | รูปแบบเดียวกับ SQLCipher 4 (AES-256, HMAC-SHA512), รหัสผ่านแยกต่อคน (key slot), recovery key, เปลี่ยนกุญแจได้ (cryptography จาก RustCrypto) |
| **ให้ AI ใช้อย่างปลอดภัย** | connection ของ AI อ่านอย่างเดียว, คอลัมน์ส่วนตัวถูก mask (`081*****78`) และใช้เดาค่าไม่ได้, จำกัดแถวและเวลาต่อคำสั่ง, safe mode, audit log, ทำสำเนาเพื่อแชร์ที่ mask แล้ว |
| **ภาษาไทย** | `COLLATE THAI` เรียงตามพจนานุกรม (สระหน้าเรียงตามพยัญชนะที่ตามมา) ใช้ใน query |
| **vector สำหรับ AI** | เก็บ embedding เป็น BLOB ในตารางธรรมดา (ไฟล์ยังเป็นของ SQLite), `vec_distance_cosine`, `vec_distance_l2`, `vec_dot` และอื่นๆ, ค้นแถวที่ใกล้ที่สุดได้ โดยข้อมูลลับยังถูกบังเมื่อ AI เป็นคนค้น |
| **เซิร์ฟเวอร์** | `phai-sql-server` พูดโปรโตคอลของ MySQL: ใช้กับ `mysql`, `mysqldump`, PHP (mysqli, PDO) และ phpMyAdmin ได้, TLS บน Windows, รันบน Linux ได้ (ยังเป็นรุ่นทดลอง) |

### ถูกต้องแค่ไหน

ทุกข้อมีหลักฐานและที่มาใน [docs/facts.md](docs/facts.md)

- **sqllogictest** ชุดทดสอบ SQL ของ SQLite: ผ่าน **622 จาก 622 ไฟล์** query 5,729,093 ข้อ ผิด 0
- **ทดสอบเทียบกับ SQLite 3.54.1 ทุกข้อ:** คำสั่งเดียวกันรันทั้งสองฝั่ง แล้วเทียบผลทุกแถว
  ข้อความ error และตัวไฟล์ และทุกไฟล์ที่ Phai SQL เขียนต้องผ่าน `PRAGMA integrity_check`
- **ทนไฟดับ:** crash test จำลองไฟดับทุกจังหวะของการเขียน (รวมเขียนได้ครึ่งหน้า) ทุกครั้งไฟล์อยู่ใน
  สภาพก่อนหรือหลัง commit
- **ไฟล์เสีย:** fuzzing ด้วย cargo-fuzz จุดที่เจอแก้หมดแล้ว ไฟล์เสียได้ error บอกว่าไฟล์เสีย
  ไม่ใช่โปรแกรมพัง (fuzz มาเป็นหลักนาทีถึงชั่วโมง ยังไม่ถึงหลายวัน)
- สิ่งที่ทำแบบ SQLite ไม่ได้ Phai SQL จะปฏิเสธพร้อมบอกเหตุผลชัดเจน (`Error::Unsupported`)
  ไม่ทำให้ต่างไปเงียบๆ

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
ฟังเฉพาะเครื่องตัวเองถ้าไม่ได้บอก ถ้าจะเปิดให้เครื่องอื่นใช้ ให้ใส่ TLS (`--tls-pfx`) หรือใช้ผ่าน VPN

### เรียน SQL

**[เรียน SQL กับ Phai](https://phai-sql.monrak.net/learn/th/index.html)** คู่มือ SQL ภาษาไทยและอังกฤษ ตั้งแต่ก้าวแรกจนถึง
ขั้นสูง 36 บท ด้วยข้อมูลร้านค้าเล็กๆ ร้านเดียว เป็นไฟล์ HTML เปิดในเบราว์เซอร์ได้เลยโดยไม่ต้องใช้เน็ต ทุกตัวอย่างในคู่มือรันจริงบน Phai SQL และตรวจกับ
SQLite ตอนสร้างหน้า ผลลัพธ์ที่เห็นจึงเป็นผลจริง (สร้างใหม่ด้วย
`cargo run --release --example learn`)

### ยังไม่มี

`ATTACH`, `EXPLAIN QUERY PLAN`, `ANALYZE`, virtual table (FTS5, R-Tree), extension และ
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
- **Given freely (วิทยาทาน):** free to use, to learn from and to build on (MIT).

### What it has

| | |
|---|---|
| **SQL** | every kind of SELECT and JOIN, subqueries, `WITH` and `WITH RECURSIVE`, window functions, UPSERT, `RETURNING`, views, triggers, generated columns, `STRICT` tables, JSON and JSON5, date functions (`timediff` too) and `printf`, `ANALYZE` (`sqlite_stat1`, `sqlite_stat4` as SQLite writes them) |
| **Writing** | transactions, savepoints, rollback-journal and WAL modes, many readers and one writer, the same file shared at once with other SQLite programs (the same locks) |
| **Encryption** | SQLCipher 4's format (AES-256, HMAC-SHA512), a password for each person (key slots), a recovery key, re-keying (cryptography from RustCrypto) |
| **Safe for AI** | an AI's connection only reads; private columns come masked (`081*****78`) and can't be used to guess values; row and time limits per statement, safe mode, an audit log, a masked copy to share |
| **Thai** | `COLLATE THAI`: Thai dictionary order (a leading vowel sorts by the consonant after it), in queries |
| **Vectors for AI** | embeddings as BLOBs in ordinary tables (the file stays SQLite's), `vec_distance_cosine`, `vec_distance_l2`, `vec_dot` and more, nearest-neighbour search, with private columns still masked when an AI searches |
| **Server** | `phai-sql-server` speaks MySQL's protocol: works with `mysql`, `mysqldump`, PHP (mysqli, PDO) and phpMyAdmin; TLS on Windows; runs on Linux (still a preview) |

### How correct it is

Every point has its evidence and source in [docs/facts.md](docs/facts.md) (in Thai).

- **sqllogictest**, SQLite's SQL test corpus: **622 of 622 files** pass, 5,729,093 queries, 0 wrong.
- **Tested against SQLite 3.54.1, statement by statement:** the same statements run on both, and
  every row, error message and the file itself are compared; every file Phai SQL writes must pass
  `PRAGMA integrity_check`.
- **Power cuts:** the crash test cuts the power at every step of a write (half-written pages too);
  each time the file is as it was before the commit or after it.
- **Damaged files:** fuzzed with cargo-fuzz and every finding fixed: a damaged file gets an error
  saying so, not a crash (fuzzed for minutes to an hour so far, not for days).
- What it can't do exactly as SQLite does, it refuses with a clear error (`Error::Unsupported`);
  it never quietly does it differently.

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
(`--tls-pfx`) or reach it over a VPN.

### Learn SQL

**[Learn SQL with Phai](https://phai-sql.monrak.net/learn/en/index.html)**: an SQL guide in Thai and English from the
first step to the advanced, 36 chapters on one small shop's data, as HTML pages that open in a
browser with no internet. Every example in it was run on
Phai SQL and checked against SQLite when the pages were made, so every result shown is real
(build it again with `cargo run --release --example learn`).

### Not there yet

`ATTACH`, `EXPLAIN QUERY PLAN`, `ANALYZE`, virtual tables (FTS5, R-Tree), extensions, and a few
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
  <sub>Phai (ไผ่) · Monrak Net · MIT, like Phai's other runtime libraries: see <a href="LICENSE">LICENSE</a></sub>
</p>
