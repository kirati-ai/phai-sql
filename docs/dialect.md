# Dialect contract: SQL แบบ MySQL บนพฤติกรรมของ SQLite

ร่างวันที่ 2026-11-28 (คืน) ตามที่ blueprint ข้อ "3. MySQL's SQL over SQLite's behaviour" กำหนดว่า
ต้องเขียนก่อนเริ่มด่าน 5 **ทุกแถวยังเป็นข้อเสนอ เจ้าของโปรเจกต์ต้องยืนยัน** ช่อง "ทำแล้ว" บอกว่า
เซิร์ฟเวอร์ตอนนี้ทำตามข้อเสนอนั้นแล้วหรือยัง

กฎเดียวที่ไม่เปลี่ยน: **ไม่มีข้อไหนที่ต่างไปเงียบๆ** ทุกข้อต้องเป็นหนึ่งในสามแบบนี้

- **เลียนแบบ (emulate):** ทำอย่าง MySQL 8.0 ทำ (ค่าตั้งต้นของ MySQL 8.0: `sql_mode` =
  `ONLY_FULL_GROUP_BY, STRICT_TRANS_TABLES, NO_ZERO_IN_DATE, NO_ZERO_DATE,
  ERROR_FOR_DIVISION_BY_ZERO, NO_ENGINE_SUBSTITUTION`)
- **ปฏิเสธ (refuse):** ตอบ error พร้อมเหตุผล
- **แบบ SQLite ที่บอกไว้ (documented):** ทำแบบ SQLite และเขียนไว้ในคู่มือของเซิร์ฟเวอร์ (และส่ง
  warning ถ้าตรวจพบตอนรันได้)

ที่มาของพฤติกรรม MySQL: คู่มือ MySQL 8.0 (เอกสาร ไม่ใช่โค้ด) และเครื่องมือ MySQL 8.0 ที่มีอยู่แล้ว
ในเครื่องนี้ (`D:\DesktopServer\mysql80`) ใช้รันเทียบได้ ห้ามอ่านโค้ด MySQL/MariaDB (GPL)

ไฟล์ไม่เปลี่ยน: ทุกข้อทำที่ชั้นเซิร์ฟเวอร์ (การแปลง SQL และการตรวจก่อนเขียน) **ไฟล์ .phdb ยังเป็นไฟล์
SQLite ธรรมดา** ใครเปิดด้วย SQLite ก็ได้ข้อมูลเดิม แต่ข้อจำกัดแบบ MySQL (ความยาว VARCHAR ช่วงของ
INT ฯลฯ) จะบังคับเฉพาะการเขียนที่มาทางเซิร์ฟเวอร์

## ตาราง

| # | เรื่อง | MySQL 8.0 | SQLite / phai-sql | ข้อเสนอ | ทำแล้ว |
|---|---|---|---|---|---|
| 1 | `VARCHAR(n)` / `CHAR(n)` ยาวเกิน | strict: error 1406 `Data too long for column 'c' at row 1` | เก็บทั้งหมด | **เลียนแบบ** strict (นับเป็นตัวอักษร ไม่ใช่ไบต์) | แล้ว (CHECK ชื่อ `phai_len_` ในตาราง, error 1406) |
| 2 | การเปรียบเทียบข้อความ | `utf8mb4_0900_ai_ci`: ไม่สนตัวพิมพ์และวรรณยุกต์/accent | `BINARY` (ตามไบต์) | **แบบ SQLite ที่บอกไว้**: เซิร์ฟเวอร์รายงาน collation เป็น `utf8mb4_bin` ทุกที่ (`SHOW COLLATION`, `information_schema`) ให้ตรงกับที่ทำจริง ภายหลังมี collation ไทยของเราเอง | รายงานแล้ว; `COLLATE utf8mb4_*_ci` ใน query เป็น `NOCASE` (ไม่สนตัวพิมพ์เฉพาะ A-Z) และ `*_bin` เป็น `BINARY`; `CONVERT(x USING utf8mb4)` และ `_utf8mb4'..'` ผ่านได้ ชุดอื่นปฏิเสธ |
| 3 | วันที่ผิด, `0000-00-00` | strict + NO_ZERO_DATE: error 1292 | ไม่มีชนิดวันที่ | **เลียนแบบ** (ปฏิเสธวันที่ผิดและวันที่ศูนย์) เก็บเป็นข้อความ ISO `YYYY-MM-DD HH:MM:SS` | แล้ว (CHECK `phai_date_`, error 1292). 2026-12-06: ค่าที่เขียนลงคอลัมน์ DATE / DATETIME / TIMESTAMP ถูกเก็บอย่างที่ MySQL เก็บ: `'2026-12-06'` ลง DATETIME เป็น `2026-12-06 00:00:00`; `2024-1-5`, `2026/12/6`, `20261206`, `2026-12-06T10:05` จัดเป็นรูปเดียวของ MySQL; ทศนิยมวินาทีปัดตามจำนวนหลักของคอลัมน์ (ทดไปวินาที วัน ปีถัดไป); เวลาถูกตัดเมื่อลง DATE (Note 1292 ของ MySQL) ใน INSERT / REPLACE VALUES, INSERT ... SET, ON DUPLICATE KEY UPDATE และ UPDATE SET: ค่าตรงๆ เขียนใหม่ในรูปของ MySQL, `?` หรือนิพจน์ห่อด้วย `phai_store_date(..., fsp)` (src/server/mysql/dates.rs) ตรวจกับ MySQL 8.0.27 ทีละกรณี. **ยัง**: INSERT ... SELECT ไม่จัดรูป ค่าที่ไม่ใช่รูปเต็มถูก CHECK ปฏิเสธด้วย 1292 (ปฏิเสธ ไม่ใช่ทำต่างไป) |
| 4 | `/` ระหว่างจำนวนเต็ม | `7/2` = `3.5000` (DECIMAL, `div_precision_increment` 4) | `7/2` = `3` | **เลียนแบบบางส่วน**: `/` ให้ REAL (`3.5`) และ `DIV` ให้จำนวนเต็ม จำนวนหลักทศนิยมที่แสดงต่างจาก MySQL (`3.5` ไม่ใช่ `3.5000`) บอกไว้ในคู่มือ | แล้ว (`a / b` เขียนเป็น `a * 1.0 / b`; `a DIV b` เป็น `CAST((a) * 1.0 / (b) AS INTEGER)` ตัดทศนิยมทิ้งเข้าหาศูนย์อย่าง MySQL: `-7 DIV 2` = `-3`) |
| 5 | หารด้วยศูนย์ | SELECT: NULL + warning; INSERT/UPDATE strict: error 1365 | NULL | SELECT เหมือนกัน; การเขียน **เลียนแบบ** (error) | แล้ว (ตัวหารใน INSERT / UPDATE / REPLACE ถูกตรวจ: error 1365; ใน SELECT ยังเป็น NULL อย่าง MySQL) |
| 6 | `INT` ล้น, `UNSIGNED`, `TINYINT` | strict: error 1264 `Out of range value` | type affinity ไม่ตรวจ | **เลียนแบบ**: ตรวจช่วงตามชนิดที่ประกาศไว้ก่อนเขียน | แล้ว (CHECK `phai_int_`, error 1264) ต่างอยู่ข้อเดียว: REAL เช่น `3.7` ลงคอลัมน์ INT ถูกปฏิเสธ ส่วน MySQL ปัดเป็น `4` |
| 7 | `TINYINT(1)` / `BOOLEAN` | ตัวเลข 0/1 | ตัวเลข | เหมือนกันอยู่แล้ว | — |
| 8 | `ENUM('a','b')`, `SET` | ตรวจค่า, เรียงตามลำดับที่ประกาศ | ไม่มี | `ENUM`: **เลียนแบบ** การตรวจค่า เก็บเป็น TEXT แต่ **เรียงตามข้อความ ไม่ใช่ตามลำดับที่ประกาศ** (บอกไว้); `SET`: **ปฏิเสธ** | แล้ว (ENUM เป็น CHECK, error 3819; SET ปฏิเสธ) |
| 9 | `AUTO_INCREMENT` | ไม่ใช้เลขซ้ำ มีช่องว่างได้ | เหมือนกันเมื่อใช้ AUTOINCREMENT | **เลียนแบบ**: `INT ... AUTO_INCREMENT PRIMARY KEY` สร้างเป็น `INTEGER PRIMARY KEY AUTOINCREMENT` | แล้ว |
| 10 | `GROUP BY` แบบหลวม | ONLY_FULL_GROUP_BY: error 1055 | ได้ (ค่าจากแถวใดแถวหนึ่ง) | **ปฏิเสธ** อย่าง MySQL ยกเว้นคอลัมน์ที่ขึ้นกับ PRIMARY KEY ที่ GROUP BY อยู่ | แล้ว (1055 / 1140 / 1463; ขึ้นกับ PRIMARY KEY ได้; `SET sql_mode` ที่ไม่มี ONLY_FULL_GROUP_BY ปิดได้) MySQL หา functional dependence ได้มากกว่านี้ บาง query ที่ MySQL รับจึงถูกปฏิเสธ |
| 11 | `"ข้อความ"` | ข้อความ (ANSI_QUOTES ปิด) | ชื่อคอลัมน์ (ถ้าไม่มีจึงเป็นข้อความ) | **เลียนแบบ**: ในเซิร์ฟเวอร์ `"..."` เป็นข้อความเสมอ, `` `...` `` เป็นชื่อ | แล้ว |
| 12 | `\|\|` | OR (deprecated) | ต่อข้อความ | **ปฏิเสธ** พร้อมบอกให้ใช้ `CONCAT()` หรือ `OR` (ความหมายกำกวม เดาผิดแล้วผลผิดเงียบ) | แล้ว |
| 13 | ชื่อตารางตัวพิมพ์เล็กใหญ่ | ตาม OS (Windows ไม่สน) | ไม่สน | **แบบ SQLite ที่บอกไว้**: ไม่สนเสมอ รายงาน `lower_case_table_names` = 1 | รายงานแล้ว |
| 14 | เทียบข้อความกับตัวเลข (`'1abc' = 1`) | แปลงข้อความเป็นตัวเลข → จริง + warning | ข้อความ ≠ ตัวเลข (affinity ของคอลัมน์ช่วยบางกรณี) | **ต้องตัดสินใจ**: ตรวจตอนรันได้ยาก ข้อเสนอคือบอกไว้ในคู่มือก่อน แล้วเพิ่ม warning เมื่อเทียบค่าต่างชนิดในภายหลัง | ยัง |
| 15 | isolation | REPEATABLE READ, row lock หลายคนเขียนพร้อมกัน | SERIALIZABLE เขียนทีละคน | **แบบ SQLite ที่บอกไว้**: `SET TRANSACTION ISOLATION LEVEL` รับได้ทุกระดับ (เข้มกว่าที่ขอเสมอ) รายงาน `transaction_isolation` = `SERIALIZABLE`; `SELECT ... FOR UPDATE` / `FOR SHARE` / `LOCK IN SHARE MODE` รับได้: ใน transaction เซิร์ฟเวอร์จองสิทธิ์เขียนก่อนอ่าน (ล็อกทั้งไฟล์แทนแถว) connection อื่นจึงรอแบบเดียวกับ row lock แล้วอ่านค่าที่ commit แล้ว; `NOWAIT` / `SKIP LOCKED` **ปฏิเสธ** (แล้ว 2026-12-06; ก่อนหน้านี้เขียนว่ารับได้แต่ที่จริงเป็น syntax error) | รายงานแล้ว; SET TRANSACTION รับได้ |
| 16 | รหัส error | 1062, 1146, 1064, 1452 ... + SQLSTATE | ข้อความแบบ SQLite | **เลียนแบบ** รหัสและ SQLSTATE ที่โปรแกรมใช้บ่อย ข้อความใช้รูปแบบ MySQL สำหรับข้อที่ map ได้ อื่นๆ ใช้ 1105 (`HY000`) กับข้อความของเรา | บางส่วน |
| 17 | affected rows ของ UPDATE | นับแถวที่ค่าเปลี่ยนจริง (ไม่ใช่แถวที่ตรง WHERE) เว้นแต่ client ขอ `CLIENT_FOUND_ROWS` | นับแถวที่ตรง WHERE | **เลียนแบบ** | แล้ว (ตารางมี rowid; ตาราง WITHOUT ROWID ยังนับแถวที่ตรง) |
| 18 | `LAST_INSERT_ID()` | id แรกของ INSERT หลายแถวล่าสุด | `last_insert_rowid()` คือ id สุดท้าย | **เลียนแบบ** ใน OK packet และ `LAST_INSERT_ID()` | บางส่วน (OK packet ส่ง rowid ล่าสุด) |
| 19 | `TIMESTAMP` กับ time zone | แปลงเป็น UTC ตาม `time_zone` ของ session | ไม่มี | **เขตเวลาเดียวทั้งเซิร์ฟเวอร์** (`phai-sql-server --time-zone +07:00`, ตั้งต้น UTC): `NOW()`, `CURRENT_TIMESTAMP`, `CURDATE()`, `DEFAULT CURRENT_TIMESTAMP` ได้เวลาของเขตนั้น `TIMESTAMP` เก็บตามที่เขียนในเขตนั้น `UNIX_TIMESTAMP()` หักเขตออก `UTC_TIMESTAMP()` ได้เวลา UTC; `SET time_zone` เป็นเขตของเซิร์ฟเวอร์ (หรือ `SYSTEM`) ได้ เขตอื่น **ปฏิเสธ** (ต้องย้ายค่า TIMESTAMP ทุกค่า) ภายในเซิร์ฟเวอร์เดียวจึงเห็นค่าเหมือน MySQL ทุกอย่าง ต่างเมื่อย้ายไฟล์ไปเซิร์ฟเวอร์ที่ตั้งเขตอื่น หรือเปลี่ยน `--time-zone` ของโฟลเดอร์ที่มีข้อมูลแล้ว (ค่า TIMESTAMP ไม่เลื่อนตาม) | แล้ว 2026-12-06 (เจ้าของสั่ง "Go ahead" กับข้อเสนอ; ข้อเสนอเดิมคือเก็บ UTC แบบ MySQL แต่ต้องแปลงทุกที่ที่อ่านคอลัมน์ จึงเลือกเขตเดียวทั้งเซิร์ฟเวอร์) |
| 20 | `ON UPDATE CURRENT_TIMESTAMP` | ตั้งเป็นเวลาปัจจุบันเมื่อคอลัมน์อื่นของแถวเปลี่ยนค่า เว้นแต่คำสั่งตั้งคอลัมน์นี้เอง | ไม่มี | **เลียนแบบ**: เครื่องหมาย `phai_on_update` ในชนิดที่ประกาศ (SHOW CREATE TABLE แสดงกลับเป็น ON UPDATE, information_schema EXTRA) และเซิร์ฟเวอร์เติม `col = CASE WHEN <คอลัมน์อื่นเปลี่ยน> THEN CURRENT_TIMESTAMP ELSE col END` ใน SET ของ UPDATE / ON DUPLICATE KEY UPDATE ที่ไม่ได้ตั้งคอลัมน์นี้ (ตรงกฎ MySQL ทุกกรณี รวมตั้งค่าเดิมซ้ำ) เฉพาะ TIMESTAMP / DATETIME; `(n)` ทศนิยมวินาที **ปฏิเสธ**; โปรแกรมที่เปิดไฟล์ด้วย SQLite เองไม่ได้การอัปเดตนี้ | แล้ว 2026-12-06 (Phai ERP: 110 คอลัมน์) |
| 21 | `ENGINE=...` | InnoDB, MyISAM, MEMORY ... | ไม่มี | รับ `InnoDB` (เรามี transaction แบบเดียวกัน) **ปฏิเสธ** engine อื่น (NO_ENGINE_SUBSTITUTION) | แล้ว |
| 22 | ชุดตัวอักษร | หลายชุด | UTF-8 | `utf8mb4` / `utf8` / `utf8mb3` รับได้ อื่นๆ (`latin1` ...) **ปฏิเสธ** | แล้ว |
| 23 | หลายคำสั่งใน COM_QUERY เดียว | ต้องมี `CLIENT_MULTI_STATEMENTS` | `execute` รับหลายคำสั่ง | **เลียนแบบ**: ไม่มี flag → error 1064 | แล้ว |
| 25 | `DECIMAL(p,s)` | ทศนิยมแม่นยำ | NUMERIC affinity เก็บเป็น REAL/INTEGER (ทศนิยมแบบ binary) | **ต้องตัดสินใจ**: ข้อเสนอคือบอกไว้ (ไม่ควรใช้กับเงินที่ต้องแม่นทุกสตางค์ ให้เก็บเป็นสตางค์ INTEGER) หรือปฏิเสธ DECIMAL | ยัง |
| 26 | foreign keys | บังคับเสมอ (`foreign_key_checks` = 1) | ปิดไว้จนกว่าจะ `PRAGMA foreign_keys = ON` | **เลียนแบบ**: ทุก connection ของเซิร์ฟเวอร์เปิด foreign keys; `SET FOREIGN_KEY_CHECKS = 0` ปิด (ไฟล์ของ mysqldump ทำแบบนี้) | แล้ว |
| 27 | user variables `@x` | มี | ไม่มี (`@x` เป็น parameter) | `SET @x = ...` และการใช้ `@x` ใน `SET` อื่น (อย่างที่ mysqldump ทำ) ได้; อ่าน `@x` ใน query **ยังปฏิเสธ** | บางส่วน |
| 28 | DDL กลาง transaction | implicit commit: `CREATE` / `ALTER` / `DROP` / `RENAME` / `TRUNCATE` commit ของที่ค้างก่อน ROLLBACK ทีหลังย้อนไม่ได้ | DDL อยู่ใน transaction ได้ ย้อนได้ | **เลียนแบบ** (phpMyAdmin ส่ง `START TRANSACTION` แล้วตามด้วย CREATE TABLE) | แล้ว; `COMMIT` / `ROLLBACK` ตอนไม่มี transaction ไม่ทำอะไร อย่าง MySQL |
| 29 | `ALTER TABLE` แบบ MySQL | `ADD PRIMARY KEY`, `ADD KEY`, `MODIFY`, `CHANGE`, `ADD CONSTRAINT ... FOREIGN KEY`, `DROP FOREIGN KEY`, `AUTO_INCREMENT = n` ฯลฯ | มีแค่ RENAME / ADD COLUMN / DROP COLUMN | **เลียนแบบ** โดยสร้างตารางใหม่ตามขั้นตอนของ SQLite (lang_altertable.html) ใน transaction เดียว แถวที่ขัดกับนิยามใหม่ (key ซ้ำ) ทำให้ทั้งคำสั่งล้มและไม่มีอะไรเปลี่ยน | แล้ว (`src/server/alter.rs`); **ปฏิเสธ**: `FIRST` / `AFTER` (ย้ายตำแหน่งคอลัมน์), ตารางที่มี trigger หรือ TEMPORARY, การเปลี่ยนชื่อคอลัมน์ที่ foreign key ของตารางอื่นชี้มา, FULLTEXT / SPATIAL |
| 30 | ชื่อ `db`.`table` | ใช้ฐานข้อมูลใดก็ได้ในคำสั่งเดียว | หนึ่งไฟล์ต่อ connection (ATTACH ได้) | ชื่อที่ขึ้นด้วยฐานข้อมูลที่ใช้อยู่ ตัดชื่อฐานข้อมูลทิ้ง; ยังไม่ได้เลือกฐานข้อมูลแล้วคำสั่งใช้ `db`.`t` ฐานเดียว ใช้ฐานนั้นชั่วคราว; ข้ามฐานข้อมูลในคำสั่งเดียว **ยังไม่ได้** (error ของ SQLite) | บางส่วน |
| 31 | บัญชีผู้ใช้ (`CREATE USER`, `GRANT`, `REVOKE`, `DROP USER`, `ALTER USER`, `SET PASSWORD`) | สิทธิ์ละเอียดระดับ server / database / table / column, ผูกกับ host | ไม่มี | **แปลงลงบทบาทของ phai-sql**: `CREATE USER` ได้ผู้ใช้บทบาท guest, `GRANT ALL PRIVILEGES ON *.*` = owner, `GRANT SELECT ON db.table` = อ่านตารางนั้น (ai / guest), `GRANT USAGE` และ `REQUIRE NONE` / `MAX_... 0` รับโดยไม่มีผล; สิทธิ์แบบอื่น (ระดับ database, INSERT ราย table ฯลฯ), host อื่นที่ไม่ใช่ `%` / `localhost` และ `RENAME USER` **ปฏิเสธ** (1235 พร้อมบอกว่าทำอะไรได้แทน); ลบหรือลดสิทธิ์ owner คนสุดท้าย **ปฏิเสธ** | แล้ว (`src/server/users.rs`; ทำได้เฉพาะ owner, คนอื่นได้ 1227; `--log` ไม่เขียนคำสั่งที่มีรหัสผ่าน) |
| 32 | schema `mysql` | ตารางจริงของระบบ | ไม่มี | **เลียนแบบแบบอ่านอย่างเดียว**: `mysql.user`, `db`, `tables_priv`, `columns_priv` ฯลฯ สร้างจากผู้ใช้จริงใน `_users.phdb` ทุกครั้งที่ถาม; owner อ่านได้ (รวม `USE mysql`, `SHOW TABLES FROM mysql`, `SHOW COLUMNS`) คนอื่นได้ 1142 / 1044 อย่าง MySQL; Host เป็น `%` เพราะผู้ใช้ที่นี่ไม่ผูกกับ host; `authentication_string` ไม่ส่งค่า hash จริง; ไม่ปรากฏใน `SHOW DATABASES` | แล้ว |
| 33 | เลขเวอร์ชันของ server | — | — | `8.0.27-phai-sql-0.1`: client เลือก syntax ตามเลขนี้ (phpMyAdmin ใช้ `CREATE USER ... IDENTIFIED WITH ... BY` ตั้งแต่ 8.0.11) และ 8.0.27 คือ MySQL ที่ใช้ client ของมันทดสอบ | แล้ว (เดิม 8.0.0) |
| 34 | `SHOW GLOBAL STATUS` / ตัวแปรที่ Advisor อ่าน | ตัวนับของ MySQL | — | **นับจริงตามที่ phai-sql ทำ ไม่สร้างตัวเลข**: Com_select, Slow_queries (เกิน long_query_time 10 วินาที; ไม่มี slow log), Sort_scan / Sort_rows / Sort_merge_passes, Handler_read_first / Handler_read_rnd_next (full scan), Select_scan / Select_full_join, Created_tmp_tables / Created_tmp_disk_tables, Opened_tables / Open_files, Table_locks_waited / Table_locks_immediate (lock ที่ได้ลบที่ต้องรอ), Slow_launch_threads; ที่เป็น 0 เพราะไม่มีจริง: Qcache_* (ไม่มี query cache), Key_* (ไม่มี MyISAM), Select_range_check, Handler_read_rnd; Sort_range เป็น 0 เพราะนับทุก sort ไว้ใน Sort_scan; ตัวแปร: key_buffer_size 0, thread_cache_size 0, tmp_table_size = temp_memory, concurrent_insert NEVER, open_files_limit = ขีดของ OS | แล้ว (`src/counters.rs`) |
| 35 | `(SELECT ...) UNION (SELECT ...)`, charset introducer (`_utf8mb4'x'`, `_latin1 ''`, `_binary 'x'`) | ได้ | SQLite ไม่รับวงเล็บรอบส่วนของ compound | วงเล็บแต่ละส่วนกลายเป็น `SELECT * FROM (SELECT ...)` ได้แถวเดียวกัน; `_utf8*` ตัดทิ้ง, `_latin1` / `_ascii` ตัดทิ้งเมื่อเป็น ASCII ล้วน (ไม่งั้น **ปฏิเสธ**), `_binary` เป็น BLOB | แล้ว |
| 24 | ชนิดคอลัมน์ใน result set | ตามชนิดที่ประกาศ | ตามค่า | ใช้ชนิดที่ประกาศของคอลัมน์ตาราง (INT→LONGLONG, REAL→DOUBLE, TEXT→VAR_STRING, BLOB→BLOB); นิพจน์ใช้ชนิดของค่าในแถวแรก; ใน prepared statement คอลัมน์ที่ไม่มีชนิดตายตัว (นิพจน์, DECIMAL ที่เป็น NUMERIC) อ่านทุกแถวก่อน แล้วเลือก: จำนวนเต็มล้วน → LONGLONG, จำนวนเต็มปนทศนิยม → NEWDECIMAL (ข้อความ อย่างที่ MySQL ส่ง DECIMAL), ทศนิยมล้วน → DOUBLE (2026-12-06) | แล้ว (แบบง่าย); SELECT จากตารางเดียวส่ง `table` / `org_table` / `org_name` และ flag ของ key (PRI / UNIQUE / MULTIPLE / AUTO_INCREMENT / NOT NULL) อย่าง MySQL ที่ phpMyAdmin ใช้หาแถวที่จะแก้ |
| 36 | `DROP DATABASE` | ลบได้แม้ connection อื่นใช้อยู่ (รอ metadata lock) | ไม่มี (ลบไฟล์) | **เลียนแบบ**: owner เท่านั้น, IF EXISTS, affected rows = จำนวนตาราง, connection ที่ใช้อยู่เหลือไม่มีฐานข้อมูล ลบ .phdb กับ -wal -shm -journal -keys; connection อื่นที่เปิดอยู่: รอได้ 10 วินาที แล้ว **ปฏิเสธ** (ไม่ลบไฟล์ออกจากใต้มือคนอื่น) | แล้ว 2026-12-06 |
| 37 | `UPDATE a JOIN b ON ... SET a.x = ...`, `UPDATE t alias SET alias.x = ...` | ได้ | `UPDATE ... FROM` (ไม่มี alias ของตารางที่แก้) | **เลียนแบบ**: เป็น `UPDATE t SET x = ... FROM b WHERE (on) AND (where)` alias เขียนเป็นชื่อตาราง; ตั้งคอลัมน์ของตารางอื่น, LEFT / RIGHT JOIN, ตารางคั่นด้วย comma, ORDER BY / LIMIT, ชื่อตารางถูกอ้างซ้ำข้างใน **ปฏิเสธ** | แล้ว 2026-12-06 |
| 38 | `HAVING` ที่ไม่มี `GROUP BY` และไม่มี aggregate | เป็นตัวกรองที่อ้าง alias ของ SELECT ได้ | error | **เลียนแบบ**: ย้ายเข้า WHERE โดยเขียน alias เป็นนิพจน์ของมัน; ชื่อที่เป็นทั้งคอลัมน์ของตารางและ alias **ปฏิเสธ** (MySQL เลือกคอลัมน์) | แล้ว 2026-12-06 |
| 39 | `GROUP BY` alias หรือเลขลำดับ กับ ONLY_FULL_GROUP_BY | นิพจน์นั้นนับว่า group แล้ว | — | **เลียนแบบ** | แล้ว 2026-12-06 |
| 40 | ฟังก์ชันวันที่และอื่นๆ | `YEAR` `MONTH` `DAY` `HOUR` `MINUTE` `SECOND` `DATEDIFF` `DATE_FORMAT` `LAST_DAY` `DATE_ADD` / `DATE_SUB` / `ADDDATE` / `SUBDATE` (INTERVAL), `GREATEST` / `LEAST` | ไม่มี | **เลียนแบบ** เขียนจากคู่มือ MySQL ตรวจกับคำตอบของ MySQL 8.0.27 ทีละข้อ (src/sql/mysqlfn.rs); วันที่ผิดได้ NULL อย่าง MySQL; `DATE_FORMAT` เลขสัปดาห์ (`%U %u %V %v %X %x`) และ INTERVAL หลายหน่วย (`DAY_HOUR` ...) **ปฏิเสธ**; GREATEST/LEAST ที่มีข้อความเทียบแบบข้อความ binary | แล้ว 2026-12-06 |
| 41 | `AUTO_INCREMENT` ที่ไม่ใช่ PRIMARY KEY ทั้งก้อน | ได้ถ้ามี key | AUTOINCREMENT ได้เฉพาะ INTEGER PRIMARY KEY | คอลัมน์ที่มี UNIQUE ของตัวเอง ใต้ PRIMARY KEY ของคอลัมน์อื่น: ตัวนับเป็น rowid, คอลัมน์ของ PRIMARY KEY เดิมเป็น UNIQUE NOT NULL (รับและปฏิเสธแถวเดียวกัน; SHOW CREATE TABLE แสดงแบบที่สลับแล้ว; SELECT ไม่มี ORDER BY ได้ลำดับตาม id); แบบอื่น **ปฏิเสธ** | แล้ว 2026-12-06 (Phai ERP: `ld_det`) |
| 42 | `int(11) unsigned`, `DEFAULT current_timestamp()` (แบบที่ MariaDB dump เขียน) | ได้ | syntax error | ตัดความกว้าง (MySQL 8 ก็ไม่ใช้), `current_timestamp()` / `NOW()` เป็น `CURRENT_TIMESTAMP`; `(n)` **ปฏิเสธ** | แล้ว 2026-12-06 |
| 43 | ลำดับของรายการ SET (`UPDATE t SET a = a + 1, b = a`) | ทำจากซ้ายไปขวา: `b` ได้ `a` ใหม่ (UPDATE ตารางเดียว และ ON DUPLICATE KEY UPDATE) | ทุกนิพจน์อ่านแถวเดิม: `b` ได้ `a` เก่า | **เลียนแบบ**: คอลัมน์ที่ถูกตั้งไปก่อนหน้าในรายการเดียวกัน ถูกเขียนแทนด้วยนิพจน์ที่ตั้งมัน (`?` นับลำดับใหม่ให้ตรง) ชื่อในซับคิวรีหาอย่างที่ MySQL หา: จากตารางของ SELECT ชั้นในสุดออกมา (alias ของ select list ด้วย) ถ้าตารางของซับคิวรีมีคอลัมน์นั้น เป็นของซับคิวรีเอง ถ้าไม่มีเลย เป็นของแถว และได้ค่าใหม่ อย่าง MySQL (`b = (SELECT a FROM o)` หลัง `a = a + 10`); `t.a` เป็นของแถว เว้นแต่ตารางในซับคิวรีใช้ชื่อ `t`; `VALUES(a)` เป็นแถวที่ใส่; UPDATE หลายตาราง ปล่อยไว้ (MySQL ไม่รับประกันลำดับ). **ปฏิเสธ** (`Error::Unsupported`) เมื่อซับคิวรีอ่าน view, CTE, table function หรือ `*` จาก derived table และชื่อนั้นเป็นคอลัมน์ที่ตั้งไปก่อน (รู้ไม่ได้ว่าเป็นของใคร) | แล้ว 2026-12-06 (src/server/mysql/updates.rs `left_to_right`; ตรวจกับ MySQL 8.0.27: `UPDATE w SET a = a + 1, b = a * 10, a = a + 100, c = (SELECT a FROM (SELECT 7 AS a) x) + a` ได้ 102, 20, 109 เท่ากัน; ซับคิวรี 11 กรณีตรงกับ MySQL) |

## คำสั่งของ PhaiSQL Server เอง: ฐานข้อมูลเข้ารหัส (2026-12-04)

MySQL ไม่มีคำสั่งเหล่านี้ จึงขึ้นต้นด้วย `PHAI` ไม่ให้ชนกัน (docs/server-encryption.md) ใช้ได้เฉพาะผู้ใช้บทบาท
owner (ไม่ใช่ owner: error 1227) และ prepare ไม่ได้ คำสั่งที่มีรหัสผ่านหรือกุญแจกู้คืนรับเฉพาะใน TLS หรือจากเครื่องเดียวกัน
(ไม่งั้น error 3159) และไม่ถูกเขียนลง `--log`

| คำสั่ง | ทำอะไร |
|---|---|
| `PHAI CREATE DATABASE x ENCRYPTED PASSWORD '...'` | ฐานข้อมูลใหม่ที่เข้ารหัส: file key สุ่ม, slot รหัสผ่านของผู้ใช้ที่สั่ง, slot กุญแจกู้คืน ได้แถวเดียว `Recovery_key` กลับมาครั้งเดียว |
| `PHAI UNLOCK DATABASE x PASSWORD '...'` | ปลดล็อก: slot รหัสผ่าน หรือไฟล์ที่ใช้รหัสผ่านเดียวแบบ SQLCipher (ไม่มี slot) เซิร์ฟเวอร์เก็บ file key ไว้ในหน่วยความจำ ทุก connection ใช้ร่วมกัน |
| `PHAI UNLOCK DATABASE x RECOVERY KEY '...'` | ปลดล็อกด้วยกุญแจกู้คืน |
| `PHAI LOCK DATABASE x` | ลบกุญแจออกจากหน่วยความจำ connection ใหม่เปิดไม่ได้ (connection ที่เปิดไว้แล้วใช้ต่อจนกว่าจะ USE ที่อื่นหรือออก) ฐานที่มี slot ของเซิร์ฟเวอร์ตอบว่าต้อง FORGET KEY ก่อน |
| `PHAI ALTER DATABASE x REMEMBER KEY` | เพิ่ม slot ของเซิร์ฟเวอร์ (บัญชี Windows ที่เซิร์ฟเวอร์รันอยู่, DPAPI) เปิดเองทุกครั้งที่เริ่ม ต้องปลดล็อกก่อน และไฟล์ต้องมี key slot |
| `PHAI ALTER DATABASE x FORGET KEY` | ลบ slot ของเซิร์ฟเวอร์ เริ่มใหม่ครั้งหน้าต้องปลดล็อก |
| `PHAI SHOW ENCRYPTION` | ทุกฐาน: `Database`, `Encrypted`, `Key_slots`, `Server_key`, `Open` (YES / NO) |

ฐานที่ล็อกอยู่: `USE` ได้ error 3185 พร้อมคำบอกว่าใครปลดล็อกได้ `SHOW DATABASES` และ
`information_schema.SCHEMATA` ยังมีชื่อ (`DEFAULT_ENCRYPTION` = `YES`) แต่ไม่เห็นตารางข้างใน

## ช่องว่างที่ยังมีอยู่ในเซิร์ฟเวอร์ตอนนี้ (ต่างไปโดยยังไม่ได้บอกตอนรัน)

เซิร์ฟเวอร์ยังเป็น **preview**: แถวที่ยัง "ยัง" ข้างบนคือที่ผลยังต่างจาก MySQL ได้ ที่สำคัญคือ
ข้อ 14 ยังต่างอยู่ (และข้อที่บอกไว้ในตาราง)
ข้อ 1, 3, 6 ทำเป็น CHECK ในตาราง: มีผลกับตารางที่สร้างผ่านเซิร์ฟเวอร์เท่านั้น ตารางที่สร้างด้วย
SQLite หรือ phai-sql โดยตรงไม่มี CHECK เหล่านี้ (ALTER TABLE ADD COLUMN ผ่านเซิร์ฟเวอร์ก็ยังไม่ใส่)

## สิ่งที่ต้องให้เจ้าของตัดสิน (สรุป)

1. ข้อ 14 (เทียบข้อความกับตัวเลข) จะยอมให้ต่างโดยบอกไว้ในคู่มือก่อนได้ไหม
2. ข้อ 2 (collation): ยอมรายงาน `utf8mb4_bin` และเปรียบเทียบตามไบต์ไปก่อน จนกว่าจะมี collation ไทย
3. ข้อ 4 (`/` ให้ REAL ไม่ใช่ DECIMAL) ยอมรับได้ไหม
4. ข้อ 8 (`ENUM` เรียงตามข้อความ) ยอมรับได้ไหม หรือควรปฏิเสธ `ENUM` ไปเลย
5. ข้อ 25 (`DECIMAL`) บอกไว้ หรือปฏิเสธ
