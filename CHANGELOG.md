# มีอะไรใหม่ใน Phai SQL · What's new

[ภาษาไทย](#ภาษาไทย) · [English](#english)

รุ่น 0.2.0 ยังเป็นรุ่นทดลอง (ก่อนเกณฑ์ 1.0) ทุกข้อมีเทสต์ และตัวเลขทุกตัวมีที่มาใน [docs/facts.md](docs/facts.md)

## ภาษาไทย

### 16 ธันวาคม 2569 · รุ่น 0.2.0

- **ใบรับรองของเครื่องยนต์** ([docs/cert/engine.md](docs/cert/engine.md)): แต่ละข้อมีหลักฐานที่รันได้ ได้แก่
  รูปแบบไฟล์ SQLite, ภาษา SQL (sqllogictest 622 จาก 622 ไฟล์ ผิด 0), SQLCipher 4, ไฟดับกลางการเขียน,
  ดิสก์เต็ม, fuzz และขีดจำกัดของ SQLite 13 จาก 15 ข้อ ที่ถึงเพดานแล้วตอบด้วยคำเดียวกับ SQLite
  (สองข้อที่เหลือปฏิเสธชัดเจน)
- **ใบรับรองของเซิร์ฟเวอร์** ([docs/cert/server.md](docs/cert/server.md)): โปรโตคอล MySQL ตรวจกับไคลเอนต์จริง
  login ที่ผิดรหัสผ่านกับผู้ใช้ที่ไม่มีอยู่ตอบเหมือนกันทุกอย่าง, ขีดจำกัด 13 ข้อ, fuzz ทั้งก่อนและหลัง login
  แก้สองจุดที่เจอ: ค่า TIME หลายวันทำให้ session ล้ม, header ของ packet ทำให้จองหน่วยความจำก่อนข้อมูลมา
  (ยังเป็นรุ่นทดลอง: ใช้ใน LAN ที่ไว้ใจได้ ยังไม่ควรเปิดสู่ภายนอก)
- **ATTACH DATABASE:** ต่อไฟล์ฐานข้อมูลอื่นได้สูงสุด 10 ไฟล์ อ่านและเขียนตาราง ดัชนี view และ trigger
  ในไฟล์ที่ต่อ (`aux.t`), ALTER, REINDEX, PRAGMA ของแต่ละไฟล์, savepoint ข้อจำกัดตอนนี้: หนึ่ง transaction
  เขียนได้ไฟล์เดียว ไฟล์ที่สองถูกปฏิเสธชัดเจน รายละเอียดใน [docs/attach.md](docs/attach.md)
- **คิวที่เป็นธรรม:** หลายคนเขียนไฟล์เดียวกันในโปรแกรมเดียว ได้คิวตามลำดับที่มา ไม่มีใครรอนานผิดปกติ
  คนอ่านที่รอก็เข้าคิวเดียวกัน
- **ทนขึ้น:** คำสั่งที่ซ้อนลึกมากบนสแตกเล็กตอบหรือปฏิเสธเสมอ ไม่ล้ม; fuzz เจอไฟล์เสียที่ทำให้ DELETE
  ขยายไฟล์ไปเกือบ 1 TB แก้แล้ว; commit ที่ดิสก์เต็มกลางทางคืนไฟล์เป็นของเดิม
- **MySQL เพิ่ม:** DECIMAL แบบ MySQL ในนิพจน์และที่เก็บ, CAST / TRUNCATE / MOD, ตัวเลขฐานสอง `b'0101'`,
  `UPDATE` / `DELETE ... LIMIT`, CREATE / DROP DATABASE แบบ prepared statement, เขตเวลาของแต่ละฐานข้อมูล
  ชุดทดสอบของ Phai ERP 14 ชุดผ่าน (903 ข้อ)
- **แก้:** ตัวนำเข้าหยุดเมื่อบรรทัดขึ้นต้นด้วยภาษาไทย; DEFAULT ที่คำนวณใน INSERT (เช่น CURRENT_TIMESTAMP)
  ปล่อยการเขียนก่อนเวลาในโหมด WAL
- **เซิร์ฟเวอร์บอกว่ารันอยู่ที่ไหน** (`server::running`) ให้ สตูดิโอฐานข้อมูลไผ่ เติมที่อยู่ให้เอง
- **Linux ARM 64-bit ใหม่:** นอกจาก Windows และ Linux x86_64 มีไฟล์สำหรับ Raspberry Pi 4 / 5 และเซิร์ฟเวอร์ ARM
  เลือกตาม `uname -m` ทุกไฟล์ Linux รวมทุกอย่างในตัว (static) ใช้ได้กับ Linux ทุกค่าย

### 6 ธันวาคม 2569

- **นำเข้าสคริปต์ MySQL / MariaDB:** ไฟล์ .sql จาก mysqldump หรือ phpMyAdmin เข้าฐานข้อมูล Phai SQL ได้ตรงๆ
  `phai-sql-server <โฟลเดอร์> --import <ชื่อฐานข้อมูล> <ไฟล์.sql> --time-zone +07:00` หรือปุ่ม
  **นำเข้าสคริปต์ MySQL...** ใน Phai Database Studio ใช้ตัวแปลงเดียวกับเซิร์ฟเวอร์ เข้าทั้งหมดหรือไม่เข้าเลย
  ค่า TIMESTAMP ที่ mysqldump เขียนเป็น UTC ย้ายเข้าเขตเวลาของไฟล์ให้ ทดสอบกับ Phai ERP ที่ dump ด้วย mysqldump
  ของ MySQL 8.0.27: 125 ตาราง 8,957 แถว จำนวนแถวตรงทุกตาราง ไฟล์ผ่าน integrity_check ใช้เวลา 2.4 วินาที
- **แปลงสคริปต์ MySQL เป็น SQL ของ Phai SQL:** `phai_sql::server::convert_mysql` และปุ่ม **แปลงสคริปต์ MySQL...**
  ใน Phai Database Studio ได้ไฟล์ที่สร้างฐานข้อมูลเดียวกันได้เอง
- **Phai ERP บน Phai SQL (ก้าวแรก):** ติดตั้งผ่านหน้าติดตั้งจริงของ ERP ได้ schema และข้อมูลตั้งต้น 285 คำสั่ง
  เข้าโดยไม่ต้องแก้ ชุดทดสอบของ ERP เอง ติดตั้ง ข้อมูลหลัก และคลังสินค้า ผ่านครบ (39, 78 และ 98 ข้อ)
  ชุดซื้อ ขาย ผลิต บัญชี ผ่านเกือบหมด ที่เหลือกำลังไล่ทีละข้อ
- **SQL แบบ MySQL รับเพิ่ม** (ทุกข้อเทียบกับ MySQL 8.0.27 ตัวจริง):
  - ฟังก์ชันวันที่ `YEAR` `MONTH` `DAY` `HOUR` `DATEDIFF` `DATE_FORMAT` `LAST_DAY` `DATE_ADD` / `DATE_SUB`
    (INTERVAL) และ `GREATEST` / `LEAST` ตรวจคำตอบกับ MySQL 81 ข้อ ตรงทั้งหมด
  - `ON UPDATE CURRENT_TIMESTAMP` ตามกฎของ MySQL ทุกกรณี
  - `UPDATE ... JOIN`, UPDATE ที่มี alias, `HAVING` ที่ไม่มี GROUP BY, `GROUP BY` ด้วย alias,
    `SELECT ... FOR UPDATE`, `DROP DATABASE`
  - dump ของ MariaDB: `int(11) unsigned`, `DEFAULT current_timestamp()`, `AUTO_INCREMENT=n`,
    AUTO_INCREMENT นอก primary key, ชื่อ index ซ้ำกันระหว่างตาราง
  - คอลัมน์ DECIMAL ใน prepared statement ส่งเป็น DECIMAL แบบ MySQL
- **เขตเวลาของเซิร์ฟเวอร์:** `--time-zone +07:00` ทำให้ `NOW()` และ `DEFAULT CURRENT_TIMESTAMP` เป็นเวลาไทย
  และ `SET time_zone = '+07:00'` ใช้ได้ (หนึ่งเขตเวลาต่อเซิร์ฟเวอร์ รายละเอียดใน [docs/dialect.md](docs/dialect.md) ข้อ 19)
- `count(*)`, `sum`, `avg` กลับมาเร็วเท่าก่อนงานความเร็วรอบสอง (ช้าลงไปราว 1.4 ms ต่อคำสั่งบนตาราง 100,000 แถว)

### 5 ธันวาคม 2569

- **Rust เร็วกว่า C: วัดใหม่ทั้งชุด** งานเดียวกัน 100,000 แถว เทียบ SQLite 3.54.1 (ภาษา C) ในโหมด WAL
  Phai SQL ชนะ 8 จาก 9 งาน (DELETE 3.5 เท่า, GROUP BY 2.9, ค้นผ่าน index 1.9) commit ทีละแถวที่เคยแพ้ 1.3 เท่า
  ตอนนี้เสมอ ผ่านเซิร์ฟเวอร์เทียบ MySQL 8.0 ชนะ 8 จาก 9 งาน commit ทีละแถวชนะทุกรอบ (เดิมช้ากว่า 4–16%)
  ที่ยังไม่ชนะ: RAM และ insert ก้อนใหญ่ผ่านเซิร์ฟเวอร์ ตัวเลขและ log ใน [docs/facts.md](docs/facts.md)
- **คืนข้อมูลจาก backup ขณะไฟล์เปิดอยู่:** `Database::restore_from(&src)` เขียน backup ทับฐานข้อมูลที่เปิดอยู่
  ในทรานแซกชันเดียว แบบ backup API ของ SQLite โปรแกรมอื่นที่เปิดไฟล์อยู่เห็นของเก่าหรือของใหม่ ไม่เห็นครึ่งๆ
  ไฟดับกลางทางก็ได้ของเก่าหรือของใหม่ แต่ละไฟล์ใช้กุญแจของตัวเอง ทดสอบเทียบกับ backup ของ SQLite ตัวจริง
  Phai Database Studio ใช้กับปุ่ม Restore แล้ว
- งานความเร็วรอบสองของ Gemini (wal-index เขียนเฉพาะส่วนที่เปลี่ยน, CHECK แบบง่ายตรวจใน Rust,
  อ่านและเขียน record เร็วขึ้น) รวมเข้าหลังตรวจ: ชุดทดสอบทั้งหมดผ่าน soak 10 นาทีผ่าน

### 4 ธันวาคม 2569

- **Phai Studio ใช้ Phai SQL เป็นหลัก:** โปรแกรมทุกตัวที่สร้างด้วย Phai Studio (ผ่าน phai-data) เปิดไฟล์ฐานข้อมูล
  ด้วย Phai SQL เป็นค่าเริ่มต้น ไม่มีไลบรารี SQLite ภาษา C อยู่ข้างในแล้ว (เหลือไว้แค่เป็นกรรมการในเทสต์)
  ไฟล์ที่ใส่รหัสผ่านเข้ารหัสแบบ SQLCipher 4 และเปิดด้วย key slots ได้ เทสต์ยืนยันว่า SQLite อ่านไฟล์ที่ Phai SQL
  เขียนได้ (integrity_check ผ่าน) และ Phai SQL อ่านไฟล์ที่ SQLite เขียนได้
- `phai_sql::gives_rows(sql)` บอกว่าคำสั่งให้แถวหรือเปลี่ยนข้อมูล ตัดสินด้วย parser แบบที่ SQLite ทำ
  (`WITH ... INSERT` เป็นการเปลี่ยนข้อมูล) สำหรับโปรแกรมที่รันคำสั่งที่คนพิมพ์มา
- **Phai SQL บน Linux:** ไฟล์เดียว (static) สำหรับ Linux 64-bit ไม่ต้องลงอะไรเพิ่ม `sudo sh install.sh`
  สร้างผู้ใช้ระบบ เก็บข้อมูลที่ `/var/lib/phai-sql` ถามรหัส admin และลง service ของ OpenRC (Alpine)
  หรือ systemd ทดสอบบน Alpine 3.24: PHP ทาง TCP และ socket, restart, reboot, ถอนแล้วติดตั้งใหม่,
  ฐานข้อมูลเข้ารหัส (ยกเว้น REMEMBER KEY ที่ยังเป็นของ Windows) ส่วน systemd ยังไม่ได้ทดสอบ
- **TLS ด้วย Rust ล้วน ทุกระบบ:** `--tls-cert` กับ `--tls-key` ใช้ไฟล์ PEM เช่นของ Let's Encrypt ได้ตรงๆ
  ด้วย rustls กับ RustCrypto ไม่ใช้ OpenSSL ทดสอบกับ `mysql --ssl-mode=VERIFY_IDENTITY` (TLS 1.3 และ 1.2)
  และ PHP mysqli / PDO ทั้งกุญแจ RSA และ ECDSA บน Windows และ Linux (`--tls-pfx` ของ Windows ใช้ได้เหมือนเดิม)
- `--require-tls` ยังให้ต่อทาง unix socket ได้ แบบ MySQL
- **เซิร์ฟเวอร์เปิดฐานข้อมูลเข้ารหัสได้ (Windows)** สั่งจากโปรแกรม MySQL ตัวไหนก็ได้:
  `PHAI CREATE DATABASE x ENCRYPTED PASSWORD '...'` (ได้กุญแจกู้คืนกลับมาครั้งเดียว),
  `PHAI UNLOCK DATABASE x PASSWORD '...'`, `PHAI LOCK DATABASE x`,
  `PHAI ALTER DATABASE x REMEMBER KEY` ให้เซิร์ฟเวอร์เปิดเองด้วยบัญชี Windows ของมัน, `PHAI SHOW ENCRYPTION`
  ใช้ได้เฉพาะเจ้าของ รับรหัสผ่านเฉพาะใน TLS หรือจากเครื่องเดียวกัน และไม่เขียนลง log
  ([docs/dialect.md](docs/dialect.md), [docs/server-encryption.md](docs/server-encryption.md))
- **พิสูจน์ว่าไม่มีอะไรหลุดลงดิสก์:** เทสต์ใหม่ค้นข้อความลับ ชื่อตาราง และชื่อคอลัมน์ ในไฟล์,
  ใน journal ระหว่าง transaction ที่ยังไม่ commit และในไฟล์ชั่วคราวระหว่างเรียงข้อมูล ไม่พบ
- **ขโมยไฟล์ไปก็อ่านไม่ได้** อธิบายชัดๆ บนเว็บและใน README พร้อมข้อจำกัดตามจริง
- **sqllogictest** หลังงานความเร็ว: ผ่าน 622 จาก 622 ไฟล์ ผิด 0

### 3 ธันวาคม 2569

- **`count(*)` ทั้งตาราง** นับจากหัวหน้าของ index: 10 ล้านแถว เร็วกว่า SQLite 3.1–3.4 เท่า (เดิมช้ากว่า 3.7 เท่า)
- **ช่วงของ index** นับทีละ leaf ทั้งหน้า: เร็วกว่า SQLite 17 เท่า (เดิมพอๆ กัน)
- **ค้นแถวด้วย rowid** อ่านจากหน้าใน cache โดยตรง: แบบฝังเร็วกว่า SQLite ในโหมด WAL 1.2 เท่า (เดิมช้ากว่า 2.9 เท่า)
- **เซิร์ฟเวอร์** เขียน packet ลง buffer ตรงๆ และ prepared statement มีทางลัด: อ่านทุกแถวเร็วกว่า MySQL 8.0
  1.3–1.7 เท่า (เดิมช้ากว่า 5–13%)
- ไฟล์เสียสองแบบที่ fuzzing เจอ (overflow chain ที่ขึ้นต้นด้วยหน้า 0, cell ที่ซ้อนกันใน leaf) ตอบว่าไฟล์เสีย แทนการล่ม
- เว็บ [phai-sql.monrak.net](https://phai-sql.monrak.net/) ขึ้นแล้ว ชื่อบนเว็บคือ Phai SQL

### 2 ธันวาคม 2569

- **[เรียน SQL กับ Phai](https://phai-sql.monrak.net/learn/th/index.html):** คู่มือภาษาไทยและอังกฤษ 36 บท ทุกตัวอย่างรันบน Phai SQL และ SQLite
- `WITH` หน้า INSERT, REPLACE, UPDATE, DELETE; recursive CTE แบบส่งทีละแถว; `ANALYZE` แบบ SQLite (STAT4)
- อ่าน covering index ทั้งก้อนแทนตาราง แบบ SQLite; `NOT INDEXED` และ `INDEXED BY`
- คำสงวนเป็นชื่อได้, `timediff()`, JSON5, ฟังก์ชัน vector (`vec_*`)

### 30 พฤศจิกายน - 1 ธันวาคม 2569

- รีวิวรอบ 4 ทั้งชั้น SQL: ค่าและฟังก์ชัน, วันที่และเวลา (ทำตาม date.c ของ SQLite ทีละบรรทัด), parser, schema,
  query engine, การแก้ข้อมูล, trigger, foreign key และการบังข้อมูลให้ AI
- หน่วยความจำ: WAL เขียนทีละ 256 KB, journal เขียนทีละก้อน, หน้าที่แก้นับรวมใน cache แบบ SQLite
- เซิร์ฟเวอร์รันบน Linux ได้, prepared INSERT เร็วขึ้น

## English

### 16 December 2026 · version 0.2.0

- **The engine's certificate** ([docs/cert/engine.md](docs/cert/engine.md)): runnable evidence for each line:
  SQLite's file format, its SQL (sqllogictest 622 of 622 files, 0 wrong), SQLCipher 4, a power cut at every
  write, a full disk, fuzzing, and 13 of SQLite's 15 limits answered in SQLite's own words at the ceiling
  (the other two refused clearly).
- **The server's certificate** ([docs/cert/server.md](docs/cert/server.md)): the MySQL protocol checked with
  real clients, a wrong password and an unknown user answered alike, 13 limits, fuzzing before and after
  login. Two things found and fixed: a TIME of many days took its session down; a packet header reserved
  memory before the bytes came. (Still a preview: use it on a LAN you trust, not open to the internet yet.)
- **ATTACH DATABASE:** up to 10 other files; their tables, indexes, views and triggers read and written
  (`aux.t`), ALTER, REINDEX, each file's PRAGMAs, savepoints. For now one transaction changes one file; a
  second is refused clearly. [docs/attach.md](docs/attach.md) has the details.
- **Fair turns:** writers on one file in one program take turns in the order they came, none waits
  unduly; waiting readers join the same line.
- **Sturdier:** very deep statements on a small stack always answer or refuse, never crash; fuzzing found a
  damaged file whose DELETE grew the file toward 1 TB, fixed; a commit that hits a full disk part way
  puts the file back.
- **More MySQL:** DECIMAL as MySQL computes and stores it, CAST / TRUNCATE / MOD, `b'0101'` literals,
  `UPDATE` / `DELETE ... LIMIT`, CREATE / DROP DATABASE as prepared statements, each database's time zone.
  Phai ERP's 14 test suites pass (903 checks).
- **Fixed:** the importer stopped at a line starting with Thai; a DEFAULT worked out in an INSERT (such as
  CURRENT_TIMESTAMP) let go of the write too early in WAL mode.
- **The server says where it runs** (`server::running`), so Phai DB Studio fills in the address itself.
- **New: 64-bit ARM Linux:** besides Windows and x86_64 Linux, a file for Raspberry Pi 4 / 5 and ARM servers;
  choose by `uname -m`. Every Linux file has everything inside (static) and runs on any Linux.

### 6 December 2026

- **Import a MySQL / MariaDB script:** a .sql from mysqldump or phpMyAdmin straight into a Phai SQL
  database, with `phai-sql-server <folder> --import <database> <file.sql> --time-zone +07:00` or the
  **Import a MySQL Script...** button in Phai Database Studio. The server's own translation; all of it
  goes in, or nothing; TIMESTAMPs mysqldump writes in UTC moved into the file's zone. Tested on Phai
  ERP dumped by MySQL 8.0.27's mysqldump: 125 tables, 8,957 rows, every table's count the same,
  integrity_check ok, 2.4 s.
- **Convert a MySQL script to Phai SQL's SQL:** `phai_sql::server::convert_mysql` and the
  **Convert a MySQL Script...** button in Phai Database Studio; the result makes the same database on
  its own.
- **Phai ERP on Phai SQL, a first step:** installed through the ERP's real installer; its schema and
  seed data (285 statements) go in unchanged. The ERP's own suites for installing, master data and
  inventory pass in full (39, 78 and 98 checks); purchasing, sales, production and accounting pass
  nearly all, the rest being found one by one.
- **More of MySQL's SQL** (each checked against MySQL 8.0.27 itself):
  - date functions `YEAR` `MONTH` `DAY` `HOUR` `DATEDIFF` `DATE_FORMAT` `LAST_DAY` `DATE_ADD` /
    `DATE_SUB` (INTERVAL), and `GREATEST` / `LEAST`: 81 answers, all the same as MySQL's;
  - `ON UPDATE CURRENT_TIMESTAMP`, MySQL's rule in every case;
  - `UPDATE ... JOIN`, UPDATE with an alias, `HAVING` without GROUP BY, `GROUP BY` an alias,
    `SELECT ... FOR UPDATE`, `DROP DATABASE`;
  - MariaDB's dumps: `int(11) unsigned`, `DEFAULT current_timestamp()`, `AUTO_INCREMENT=n`,
    AUTO_INCREMENT outside the primary key, index names repeated across tables;
  - DECIMAL columns in prepared statements sent as DECIMAL, as MySQL sends them.
- **The server's time zone:** `--time-zone +07:00` gives Thai time to `NOW()` and `DEFAULT
  CURRENT_TIMESTAMP`, and `SET time_zone = '+07:00'` is taken (one zone per server; see
  [docs/dialect.md](docs/dialect.md), row 19).
- `count(*)`, `sum`, `avg` as fast again as before the second speed work (it had cost about 1.4 ms a
  query on 100,000 rows).

### 5 December 2026

- **Rust faster than C, measured again:** the same work on 100,000 rows against SQLite 3.54.1 (written
  in C), WAL mode: Phai SQL wins 8 of 9 tasks (DELETE 3.5×, GROUP BY 2.9×, lookups by index 1.9×);
  single-row commits, 1.3× slower before, are now even. Through the server against MySQL 8.0: 8 of 9,
  single-row commits faster in every round (4-16% slower before). Not ahead yet: RAM, and a big insert
  through the server. Numbers and logs in [docs/facts.md](docs/facts.md).
- **Restore a backup while the file is open:** `Database::restore_from(&src)` writes a backup over an
  open database as one transaction, as SQLite's backup API does: programs with the file open see the
  old or the new, never half; a power cut leaves one or the other; each file keeps its own key. Tested
  against SQLite's own backup. Phai Database Studio's Restore uses it.
- Gemini's second speed work (the wal-index written only where it changed, simple CHECKs tested in
  Rust, faster record reading and writing) merged after review: the whole suite passes, the 10-minute
  soak passes.

### 4 December 2026

- **Phai Studio runs on Phai SQL:** every program made with Phai Studio (through phai-data) opens its
  database files with Phai SQL by default; the C SQLite library is no longer inside (only the tests'
  referee). A file with a password is encrypted as SQLCipher 4 does, and opens with key slots. Tests check
  that SQLite reads what Phai SQL wrote (integrity_check ok) and Phai SQL reads what SQLite wrote.
- `phai_sql::gives_rows(sql)` says whether a statement gives rows or changes the database, decided by
  the parser as SQLite does (`WITH ... INSERT` is a change), for programs that run what a person typed.
- **Phai SQL on Linux:** one static file for 64-bit Linux, nothing else to install. `sudo sh install.sh`
  makes a system user, keeps the data in `/var/lib/phai-sql`, asks for admin's password and installs an
  OpenRC (Alpine) or systemd service. Tested on Alpine 3.24: PHP over TCP and the socket, restart,
  reboot, remove and reinstall, encrypted databases (except REMEMBER KEY, still Windows only); systemd
  not tested yet.
- **TLS in Rust all through, on every system:** `--tls-cert` and `--tls-key` take PEM files such as
  Let's Encrypt's, with rustls and RustCrypto, no OpenSSL. Tested with `mysql --ssl-mode=VERIFY_IDENTITY`
  (TLS 1.3 and 1.2) and PHP's mysqli / PDO, RSA and ECDSA keys, on Windows and Linux (Windows'
  `--tls-pfx` works as before).
- `--require-tls` still lets the unix socket in, as MySQL does.
- **The server opens encrypted databases (Windows)**, from any MySQL program:
  `PHAI CREATE DATABASE x ENCRYPTED PASSWORD '...'` (a recovery key comes back once),
  `PHAI UNLOCK DATABASE x PASSWORD '...'`, `PHAI LOCK DATABASE x`,
  `PHAI ALTER DATABASE x REMEMBER KEY` to have the server open it on its own under its Windows
  account, `PHAI SHOW ENCRYPTION`. An owner's only; a password only inside TLS or from this
  computer, never logged ([docs/dialect.md](docs/dialect.md), [docs/server-encryption.md](docs/server-encryption.md)).
- **Proved that nothing leaks to the disk:** a new test looks for the secret text, the table and
  the column names in the file, in the journal of a transaction not yet committed and in a sort's
  temporary files while it runs, and finds none.
- **Stolen, and still unreadable**, spelled out on the site and in the README, with its limits.
- **sqllogictest** after the speed work: 622 of 622 files, none wrong.

### 3 December 2026

- **`count(*)` of a whole table** counted from the index's page headers: 10 million rows, 3.1-3.4×
  faster than SQLite (it was 3.7× slower).
- **Index ranges** counted a whole leaf at a time: 17× faster than SQLite (it was about even).
- **Lookups by rowid** read cached pages in place: embedded, 1.2× faster than SQLite in WAL mode
  (it was 2.9× slower).
- **The server** writes packets straight into its buffer, and prepared statements take a short
  path: reading every row is 1.3-1.7× faster than MySQL 8.0 (it was 5-13% slower).
- Two kinds of damaged file fuzzing found (an overflow chain starting at page 0, overlapping cells
  on a leaf) are refused as damaged instead of crashing.
- The site [phai-sql.monrak.net](https://phai-sql.monrak.net/) is up; the name on the web is Phai SQL.

### 2 December 2026

- **[Learn SQL with Phai](https://phai-sql.monrak.net/learn/en/index.html):** a 36-chapter guide in
  Thai and English, every example run on Phai SQL and SQLite.
- `WITH` before INSERT, REPLACE, UPDATE, DELETE; recursive CTEs streamed; `ANALYZE` as SQLite's (STAT4).
- A covering index read whole in place of the table, as SQLite does; `NOT INDEXED` and `INDEXED BY`.
- Keywords as names, `timediff()`, JSON5, vector functions (`vec_*`).

### 30 November - 1 December 2026

- Review round 4 over the whole SQL layer: values and functions, dates and times (SQLite's date.c
  followed line by line), the parser, the schema, the query engine, data changes, triggers,
  foreign keys and the AI masking guard.
- Memory: the WAL written 256 KB at a time, the journal a chunk at a time, changed pages counted in
  the cache as SQLite counts them.
- The server runs on Linux; prepared INSERTs are faster.
