# ใบรับรองของเครื่องยนต์ phai-sql (มาตรฐานที่ทำตาม และหลักฐาน)

ใบนี้บอกผู้ใช้ว่า phai-sql ทำตามมาตรฐานใด และแต่ละข้อตรวจด้วยอะไร รูปแบบเดียวกับใบรับรองของประตู
(`D:\Project.Rust\phai-os\docs\cert\README.md`): แต่ละข้อเขียนว่า **ผ่าน** ได้เมื่อมีหลักฐานที่รันได้เท่านั้น
ข้อที่ยังไม่ครบเขียนตรง ๆ ว่ายังไม่ครบ และขาดอะไร เซิร์ฟเวอร์ MySQL ของ phai-sql เป็นประตู มีใบของมันเอง (ยังไม่เขียน)

ผู้ตัดสินคือ SQLite 3.54.1 (ฝังมากับ rusqlite, libsqlite3-sys 0.40.0): test รันคำสั่งเดียวกันบนทั้งสองตัว
(`tests/common/mod.rs`, `Pair`) และเทียบคำตอบ ข้อความผิดพลาด และไฟล์

## ใบมีอะไร

1. **มาตรฐาน:** รูปแบบไฟล์ของ SQLite, ภาษา SQL ของ SQLite, การเข้ารหัสของ SQLCipher 4
2. **ขีดจำกัด:** ทุกเพดานของ SQLite (sqlite.org/limits.html) ที่ถึงแล้วได้คำตอบเดียวกัน เกินแล้วถูกปฏิเสธด้วยคำของ SQLite
   และไม่มีอะไรที่โตตามที่ผู้ใช้สั่งก่อนตรวจเพดาน
3. **ความทนทาน:** ไฟดับกลางการเขียน, ไฟล์เสีย, ข้อมูลมั่ว (fuzz), สแตกเล็ก, หลายคนเขียนพร้อมกัน
4. **ชุดทดสอบจากข้างนอก:** sqllogictest ของ SQLite, โปรแกรมที่คนใช้จริง

สิ่งที่ phai-sql ไม่อ้าง: "ISO SQL" (SQLite เองไม่อ้าง), FIPS หรือการรับรองจากหน่วยงานใด

## 1. มาตรฐาน

| มาตรฐาน | หลักฐาน | ผล |
|---|---|---|
| รูปแบบไฟล์ SQLite (sqlite.org/fileformat2.html) | ทุกไฟล์ที่ phai-sql เขียนผ่าน `PRAGMA integrity_check` ของ SQLite (`tests/integrity.rs`, `write.rs`, `wal.rs`, `vacuum.rs`, `auto_vacuum.rs`); SQLite อ่านไฟล์ของ phai-sql และ phai-sql อ่านไฟล์ของ SQLite (`tests/differential.rs`); ไฟล์ 6.9 GB ผ่าน | ผ่าน |
| ภาษา SQL ของ SQLite | sqllogictest 622 จาก 622 ไฟล์, 5,729,093 query และ 210,786 คำสั่ง ผิด 0 (ข้าม 1,466,249 query ที่เป็นของฐานข้อมูลอื่น; รันบนโค้ดหลังงานขีดจำกัด, release 187 วินาที); test ที่เทียบกับ SQLite 70 ไฟล์ | ผ่าน |
| สิ่งที่ทำต่างจาก SQLite ไม่ได้ | ปฏิเสธด้วย `Error::Unsupported` เสมอ ไม่ทำต่างโดยเงียบ (`tests/quiet_differences.rs`) | ผ่าน |
| SQLCipher 4 (AES-256-CBC, HMAC-SHA512, PBKDF2-HMAC-SHA512 256,000 รอบ) | เปิดไฟล์ที่ SQLCipher ทำ และ SQLCipher เปิดไฟล์ของ phai-sql (`tests/sqlcipher.rs`, `tests/sqlcipher/`); บิตที่ถูกพลิกถูกจับ (`tests/encrypt.rs`); การเข้ารหัสจาก RustCrypto เท่านั้น | ผ่าน |
| WAL และล็อกร่วมกับโปรแกรมอื่น | สองโปรแกรมบนไฟล์เดียว (`tests/wal.rs`, `tests/concurrency.rs`, `tests/journal_sqlite.rs`) | ผ่าน |

## 2. ขีดจำกัด

ค่าจาก sqliteLimit.h ของ SQLite 3.54.1 แต่ละแถว: ที่เพดานทั้งสองตอบเหมือนกัน เกินเพดานทั้งสองปฏิเสธด้วยคำเดียวกัน
test อยู่ใน `tests/limits.rs` (ทุก test ในไฟล์ใช้ `Pair`)

| เพดาน | ค่า | เกินแล้ว (คำของ SQLite) | test | ผล |
|---|---|---|---|---|
| ความยาวสตริงหรือ BLOB | 1,000,000,000 ไบต์ | string or blob too big | `length` (zeroblob, randomblob, printf, substr), `length_made_long` (`\|\|`, hex, replace) | ผ่าน |
| ความยาวคำสั่ง SQL | 1,000,000,000 ไบต์ | statement too long | `length_made_long` | ผ่าน (ดูหมายเหตุ 1) |
| คอลัมน์ | 2000 | too many columns on X / in result set / in index / in set list; too many terms in ORDER BY / GROUP BY clause | `column` (ตาราง, ALTER ADD COLUMN, SELECT, `*` ของสองตาราง, VIEW, ORDER BY, GROUP BY, ดัชนี, VALUES, INSERT, UPDATE) | ผ่าน |
| ความลึกของนิพจน์ | 1000 | Expression tree is too large (maximum depth 1000) | `tests/deep_sql.rs` | ผ่าน |
| SELECT ที่ต่อกันด้วย UNION ฯลฯ | 500 | too many terms in compound SELECT | `compound_select` | ผ่าน |
| อาร์กิวเมนต์ของฟังก์ชัน | 1000 | too many arguments on function F | `function_arg` | ผ่าน |
| เลขตัวแปร ?NNN | 32766 | variable number must be between ?1 and ?32766; too many SQL variables | `variable_number` | ผ่าน |
| ความยาวแบบของ LIKE / GLOB | 50,000 ไบต์ | LIKE or GLOB pattern too complex | `like_pattern_length` (รวม GLOB ดาวมากมายกับข้อความยาว: เวลาไม่โตแบบยกกำลัง) | ผ่าน |
| ตารางในหนึ่ง join | 64 | at most 64 tables in a join | `tables_in_a_join` | ผ่าน |
| รายการใน FROM | 200 | too many FROM clause terms, max: 200 | `tables_in_a_join` | ผ่าน |
| ความลึกของ trigger (และ ON DELETE CASCADE) | 1000 | triggers nested too deep | `trigger_depth`, `trigger_depth_on_a_small_stack` | ผ่าน |
| ขนาดหน้า | 65536 | ค่าที่เกินหรือไม่ใช่กำลังสองถูกละ | `page_size_and_count` | ผ่าน |
| จำนวนหน้าสูงสุด (`PRAGMA max_page_count`) | 4294967294 | — | `page_size_and_count`: ปฏิเสธชัดเจน (Unsupported) | ยังไม่ทำ |
| ความลึกของตัวแยกคำ (parser) | 2500 | Recursion limit | `tests/deep_sql.rs` | ไม่ครบ (หมายเหตุ 2) |
| ATTACH | 10 | too many attached databases - max 10 | `tests/attach.rs` (`names_and_the_limit`) | ผ่าน (ระยะ 1-2: อ่านและเขียนตาราง ดัชนี view และ trigger ของไฟล์ที่ต่อ; ธุรกรรมที่เขียนหลายไฟล์ยังปฏิเสธชัดเจน, docs/attach.md) |

หมายเหตุ
1. ชุดยาว (`PHAI_LONG_LIMITS=1`, หน่วยความจำราว 3 GB) รันใน release เท่านั้น: ใน debug ฟังก์ชันที่สร้างสตริงพันล้านไบต์ช้าเกินไป
2. phai-sql ไม่ล้มเมื่อสแตกไม่พอ: ทุกการเดินลงลึกตรวจสแตกที่เหลือ (`src/stack.rs`) และปฏิเสธด้วยคำชัดเจน
   บนสแตกปกติ (8 MB) ยอมรับวงเล็บซ้อนราว 480 ชั้น ส่วน SQLite ยอมถึง 2500 ชั้น: phai-sql ปฏิเสธเร็วกว่า ไม่ใช่ต่างอย่างเงียบ
   บนสแตก 1 MiB ทุกความลึก 1 ถึง 1000 ของ 12 รูปแบบได้คำตอบหรือคำปฏิเสธ (`every_depth_answers_or_refuses_on_a_small_stack`)
3. randomblob() และ random() เอาค่าสุ่มจากเคอร์เนล (getrandom) เช่นเดียวกับที่ SQLite ใช้ ChaCha20 ที่ระบบให้เมล็ด

## 3. ความทนทาน

| เรื่อง | หลักฐาน | ผล |
|---|---|---|
| ไฟดับที่ทุกการเขียน | VFS ที่ตัดการเขียนทุกจุด ทั้ง rollback และ WAL, ทั้งไฟล์ธรรมดาและเข้ารหัส (`tests/crash_encrypted.rs`, `tests/journal_modes.rs`): หลังตัดได้ข้อมูลก่อนหรือหลัง commit เท่านั้น และผ่าน integrity_check | ผ่าน |
| ดิสก์เต็ม | `tests/full_disk.rs` | ผ่าน |
| soak 10 นาที | rollback และ WAL, หลายโปรแกรม (`examples/soak.rs`) | ผ่าน บนโค้ด B-tree ล่าสุด |
| fuzz | `cargo-fuzz` บนโค้ดหลังงานขีดจำกัด (2026-12-16): `sql` 36,402 รอบ, `sidecar` 10,713, `mysql` 265,607 อย่างละ 1 ชั่วโมง ไม่เจอ; `file` เจอ 1 (ไฟล์เสียที่ DELETE ไปแก้หน้าที่เกินท้ายไฟล์ จนขอหน่วยความจำ 1 TB) แก้แล้วพร้อมเทสต์ (`tests/integrity.rs`), แล้วรันใหม่ 3 ชั่วโมง 643,748 รอบ ไม่เจอ | ผ่าน |
| สแตกเล็ก (1 MiB, debug) | `tests/deep_sql.rs`: ไม่มีความลึกใดทำให้ล้ม | ผ่าน |
| หลายคนเขียนและอ่านในโปรแกรมเดียว | `tests/busy_load.rs`: ผู้เขียน 8 คนได้ส่วนแบ่งเท่าๆ กัน (rollback และ WAL); ผู้เขียน 4 คนกับผู้อ่านที่เปิดไฟล์ใหม่ทุกครั้ง 4 คน ทุกผู้อ่านได้อ่าน ไม่มีใครรอเกิน 0.5 วินาที (ก่อนแก้: อ่านได้ 1-5 ครั้ง รอ 1.1 วินาที) | ผ่าน (6 รอบติดกันบนเครื่องที่ยุ่ง) |

## 4. ชุดทดสอบจากข้างนอก

| ชุด | ผล |
|---|---|
| sqllogictest (SQLite, public domain) | 622/622 ไฟล์ ผิด 0 (บนโค้ดหลัง ATTACH ระยะ 2, view และ trigger ของไฟล์ที่ต่อ: 2026-12-16) |
| ไคลเอนต์ MySQL 8.0 `mysql`, `mysqldump`, PHP 8.2 mysqli และ PDO (`tests/server.rs`) | ผ่าน (เป็นของใบประตู) |
| TCL test ของ SQLite (ชุดหลักของ SQLite เอง) | ยังไม่มี: ต้องดาวน์โหลด รอเจ้าของอนุญาต |

## ผล

ขีดจำกัด: 13 จาก 15 เพดานผ่าน, 2 ข้อยังไม่ครบ (max_page_count, ความลึกของ parser) ทุกข้อที่ไม่ครบปฏิเสธชัดเจน ไม่มีข้อใดทำต่างอย่างเงียบ
ที่ยังต้องทำเพื่อให้ทั้งใบผ่าน: ATTACH ที่เหลือ (ธุรกรรมข้ามไฟล์, KEY), max_page_count,
TCL test ของ SQLite (เมื่อได้รับอนุญาตดาวน์โหลด)
