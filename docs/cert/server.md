# ใบรับรองของเซิร์ฟเวอร์ phai-sql (ประตู)

เซิร์ฟเวอร์ของ phai-sql (`phai-sql-server`, `src/server/`) พูดโปรโตคอลของ MySQL ให้โปรแกรมจากเครื่องอื่นต่อเข้ามา จึงเป็นประตู
ใบนี้ใช้รูปแบบเดียวกับใบรับรองของประตูทุกใบ (`D:\Project.Rust\phai-os\docs\cert\README.md`) มีสี่ส่วน แต่ละส่วนเขียนว่า **ผ่าน**
ได้ก็ต่อเมื่อมีหลักฐานที่รันได้ ส่วนเครื่องยนต์ที่อยู่ข้างหลังมีใบของตัวเองแยกไว้ ([engine.md](engine.md))

ประตูนี้จะเป็นทางหลักของเครื่องได้เมื่อใบครบ ระหว่างที่ยังไม่ครบ ค่าเริ่มต้นของมันคือฟังที่ 127.0.0.1 เท่านั้น

## 1. มาตรฐาน: MySQL Client/Server Protocol

สเปกคือเอกสารโปรโตคอลของ MySQL (dev.mysql.com/doc/dev/mysql-server/latest/PAGE_PROTOCOL.html) ซึ่งไม่ได้เขียนแบบ RFC
(ไม่มีคำ MUST) ทุกแถวจึงตัดสินด้วยโปรแกรมที่คนใช้จริงซึ่งต่อเข้ามา คือไคลเอนต์ `mysql` 8.0, `mysqldump`, PHP 8.2 mysqli และ PDO, phpMyAdmin
ถ้าโปรแกรมเหล่านี้ทำงานได้ถูก ก็ถือว่าทำตามสเปก

| ข้อในสเปก | ไผ่ทำอย่างไร | test | ผล |
|---|---|---|---|
| การแบ่งแพ็กเก็ต (ความยาว 3 ไบต์และเลขลำดับ; payload ตั้งแต่ 16 MB - 1 ขึ้นไปแบ่งเป็นหลายแพ็กเก็ต) | `proto::Conn::read_into` และ `write` | `server::proto::tests` (`zero_alloc_packets_match_reference_bytes`, `a_header_alone_takes_no_memory`) | ผ่าน |
| Handshake v10 | `session::handshake` | ทุก test ใน `tests/server*.rs` | ผ่าน |
| HandshakeResponse41 (เฉพาะ 4.1; ไคลเอนต์ที่เก่ากว่านั้นได้ 1251) | `session::parse_response` | `tests/server_cert.rs`, fuzz | ผ่าน |
| SSLRequest แล้วจึงเป็น TLS | SChannel พร้อม PFX บน Windows, rustls พร้อมไฟล์ PEM | `tests/server.rs` `tls`, `tls_from_pem_files`; `tests/server_socket.rs` | ผ่าน |
| AuthSwitchRequest (ไคลเอนต์ที่ขอ mysql_native_password ถูกขอให้ใช้ caching_sha2_password แทน) | `session::serve` | `server_cert.rs` `an_older_method_is_switched_and_an_unknown_command_refused` | ผ่าน |
| caching_sha2_password: fast auth, full auth (ใน TLS, ผ่าน socket หรือใช้กุญแจ RSA แบบ OAEP) | `auth.rs`, `session::full_auth` | `tests/server_encryption.rs`, `tests/server.rs` `user_accounts`, `server_cert.rs` | ผ่าน |
| OK, ERR, EOF และ CLIENT_DEPRECATE_EOF | `proto.rs` | ทุกไคลเอนต์ใน `tests/server.rs` | ผ่าน |
| COM_QUERY พร้อม text resultset และหลายคำสั่ง (MULTI_STATEMENTS/RESULTS) | `session.rs` | `the_mysql_command`, `mysqldump_and_back`, `phpmyadmin_import_and_alter` | ผ่าน |
| COM_STMT_PREPARE / EXECUTE / SEND_LONG_DATA / CLOSE / RESET พร้อม binary resultset | `session.rs`, `proto::binary_param` | `databases_as_prepared_statements`, `caps_on_long_data_and_prepared_statements` | ผ่าน |
| COM_INIT_DB, COM_PING, COM_QUIT, COM_FIELD_LIST, COM_STATISTICS, COM_SET_OPTION, COM_RESET_CONNECTION | `session.rs` | `tests/server.rs`, `server_cert.rs` (`still_serving`) | ผ่าน |
| คำตอบผิดพลาดใช้เลขและ SQLSTATE เดียวกับ MySQL (1045, 1040, 1153, 1461, 3159 ...) | `proto::err_packet` | `server_security.rs`, `server_cert.rs` | ผ่าน |

ที่ไม่ทำ (ปฏิเสธชัดเจน ไม่เงียบ): ใบรับรองฝั่งไคลเอนต์ (REQUIRE X509 / SUBJECT), การบีบอัด (CLIENT_COMPRESS ไม่ได้เสนอให้), COM_BINLOG_DUMP และ replication
(คำสั่งที่ไม่รู้จักได้ 1047 Unknown command และ session ยังทำงานต่อ: `an_older_method_is_switched_and_an_unknown_command_refused`)

## 2. เวลาคงที่

| ที่แตะความลับ | ทำอย่างไร | ผล |
|---|---|---|
| ตรวจคำตอบของ fast auth (SHA-256 ของ scramble) | `auth::check` เทียบทุกไบต์ ไม่หยุดที่ไบต์แรกที่ต่างกัน | ผ่าน (อ่านโค้ด) |
| ตรวจรหัสผ่านแบบ legacy | `auth::same` แบบเดียวกัน; คำตอบว่างก็ใช้ `same` (เดิมใช้ `==` เทียบกับ verifier ของรหัสว่าง ซึ่งเป็นค่าของเซิร์ฟเวอร์เองทั้งสองฝั่ง แต่แก้ให้เป็นทางเดียวกันแล้ว) | ผ่าน (อ่านโค้ด) |
| Argon2 ของรหัสผ่านที่เก็บ | crate `argon2` ของ RustCrypto | ไม่ใช่โค้ดของไผ่ (ดูข้อที่ยังขาด) |
| ผู้ใช้ที่ไม่มีในระบบ | ผ่านขั้นตอนเดียวกันกับรหัสผ่านที่ผิด ตรวจกับ hash ที่ไม่มีรหัสใดตรง แล้วรอ 1 วินาทีเท่ากัน ข้อความต่างกันแค่ชื่อ | `a_wrong_password_and_an_unknown_user_answer_alike` ผ่าน |
| RSA ของ full auth | crate `rsa` 0.10 (แก้ RUSTSEC-2023-0071 แล้ว) | ไม่ใช่โค้ดของไผ่ |

## 3. ขีดจำกัด

| สิ่งที่คนนอกส่งมาได้ | เพดาน | เกินแล้ว | test | ผล |
|---|---|---|---|---|
| แพ็กเก็ตก่อนยืนยันรหัส | 64 KB | ปิดการเชื่อมต่อ ไม่รับข้อมูลนั้น | `a_login_packet_past_64_kb_is_refused` | ผ่าน |
| แพ็กเก็ตหลังยืนยันรหัส (max_allowed_packet) | 64 MB | ปิดการเชื่อมต่อ | `server::proto::tests::a_header_alone_takes_no_memory` | ผ่าน |
| หน่วยความจำที่ header สั่งให้จอง | เพิ่มขึ้นทีละ 1 MB ตามข้อมูลที่มาถึงจริง (เดิมจองเท่าที่ header บอกทันที ทำให้ผู้ใช้ที่ login แล้ว 64 คนจองได้ 4 GB โดยไม่ต้องส่งข้อมูลจริง) | — | `a_header_alone_takes_no_memory` | ผ่าน |
| จำนวนการเชื่อมต่อพร้อมกัน | 64 (`max_connections`) | 1040 Too many connections ตอบก่อน handshake | `too_many_connections_are_answered_1040` | ผ่าน |
| เวลาสำหรับ login ทั้งหมด (ไม่ใช่นับต่อครั้งที่อ่าน) | 10 วินาที | ปิดการเชื่อมต่อ | `a_slow_login_is_cut_off` | ผ่าน |
| เวลาที่การเชื่อมต่อว่างได้ (wait_timeout) | 8 ชั่วโมง | ปิดการเชื่อมต่อ | — | ยังไม่มี test |
| เวลาที่เขียนคำตอบได้ | 60 วินาที | ปิดการเชื่อมต่อ | — | ยังไม่มี test |
| รหัสผ่านผิด | รอ 1 วินาทีทุกครั้ง; Argon2 รันได้ทีละตัว (ตัวละ 19 MB) | 1045 | `a_wrong_password_and_an_unknown_user_answer_alike` | ผ่าน |
| prepared statement ต่อการเชื่อมต่อ | 16,382 | 1461 | `caps_on_long_data_and_prepared_statements` | ผ่าน |
| long data ของ statement หนึ่ง | 64 MB | 1153 | `caps_on_long_data_and_prepared_statements` | ผ่าน |
| ความลึกของคำสั่งและแบบของ LIKE | ตามใบของเครื่องยนต์ | 1235 / 1105 / ปฏิเสธ | `deep_statements_and_patterns_dont_bring_the_server_down` | ผ่าน |
| คำสั่งของ guest | 5 วินาทีต่อคำสั่ง | หยุด | `a_guest_sees_and_runs_only_what_it_may` | ผ่าน |

ข้อที่ยังเปิดอยู่: ที่อยู่ IP เดียวยึดได้ครบทั้ง 64 ช่อง โดยถือ login ค้างไว้ช่องละไม่เกิน 10 วินาทีแล้วเปิดใหม่ คนอื่นจะได้คำตอบ 1040
ระหว่างนั้น (ตัวรันของ PHS มีเพดานต่อที่อยู่แล้ว คือ `max_per_ip`) **ข้อเสนอ:** ให้แต่ละที่อยู่ที่ไม่ใช่เครื่องนี้ login ค้างได้พร้อมกันไม่เกิน 8
การเชื่อมต่อ ส่วนการเชื่อมต่อที่ login แล้วไม่นับ เรื่องนี้เปลี่ยนพฤติกรรมกับลูกค้าที่ใช้ pool จึงรอเจ้าของตัดสินก่อน

## 4. fuzz

| ตัวอ่าน | ทาง | ผล |
|---|---|---|
| HandshakeResponse41 (ก่อนยืนยันรหัส), การแปลง SQL ของ MySQL, พารามิเตอร์แบบ binary | `fuzz_input` ทั้งใน `cargo-fuzz` (`fuzz/fuzz_targets/mysql.rs`) และใน `tests/server_cert.rs` `fuzz_what_a_client_sends_first` (ค่าเริ่มต้น 20,000 รอบ ราว 1 วินาที ตั้งได้ด้วย `PHAI_FUZZ_ROUNDS`) | 20,000 รอบผ่าน หลังแก้สิ่งที่เจอ **เจอ 1 และแก้แล้ว:** พารามิเตอร์ TIME ที่มีจำนวนวันมาก ทำให้ `days * 24` ล้น u32 แล้ว session ล้ม (`a_time_of_any_days`) |
| ทั้งการเชื่อมต่อ: แพ็กเก็ตสุ่มก่อน login และคำสั่งทุกชนิดหลัง login (statement ที่มีอยู่จริงและที่ไม่มี) | `fuzz_on_the_wire` บนเซิร์ฟเวอร์จริง นับ panic ของทุก thread และเช็กว่าไม่มี session ค้าง | ผ่านตามรอบค่าเริ่มต้น: 40 การเชื่อมต่อ (10 ก่อน login, 30 หลัง login คนละ 20 คำสั่ง) 2.8 วินาที |
| `cargo-fuzz` mysql 1 ชั่วโมง (265,607 รอบ) บนโค้ดก่อนเพิ่มตัวอ่าน handshake | engine.md ส่วนที่ 3 | ผ่าน แต่ต้องรันใหม่: ตอนนั้นยังไม่ได้ป้อนเข้า handshake |

## ที่ยังขาดก่อนใบนี้จะครบ

1. **fuzz ยาว** ของ `mysql` (มีตัวอ่าน handshake แล้ว) 1 ชั่วโมง และ `fuzz_on_the_wire` ด้วย `PHAI_FUZZ_ROUNDS=1000000` ต้องรันตอนเครื่องว่าง
2. **เพดานต่อที่อยู่** สำหรับ login ที่ค้างอยู่ (ข้อเสนอในส่วนที่ 3)
3. **test ของเวลาว่างและเวลาเขียน** (8 ชั่วโมง และ 60 วินาที): ต้องตั้งค่าให้สั้นลงตอนทดสอบ
4. **TLS และการเข้ารหัสมาจาก crate ภายนอก** (rustls, rustls-rustcrypto, rsa, argon2, SChannel) ตามข้อตัดสินใน blueprint-conflicts.md 4ข
   ประตูทุกตัวต้องเหลือชุดเดียวที่ phai-os เซิร์ฟเวอร์นี้จะย้ายไปใช้ phai-tls และ phai-crypto ของ phai-os เมื่อใบของสองตัวนั้นครบ
   (ใบของ phai-tls ยังไม่ครบ)

## ผล

รันครั้งสุดท้าย (2026-12-16, debug, โค้ดของ commit นี้): ชุด test ทั้งหมดของ phai-sql 76 ไฟล์ ผ่าน 463 ตัว ตก 1 ตัว คือ `sqlcipher.rs`
สาเหตุไม่ใช่โค้ดของใบนี้ แต่เป็น race ใน test เอง: หลาย test build ตัว probe พร้อมกันบน target ที่ว่าง แก้ให้ build ได้ทีละตัวแล้วรันใหม่ ผ่าน 5/5
`server_cert.rs` ผ่าน 6 ตัวใน 5 วินาที และ unit test ของ `server::` ผ่าน 47 ตัว


ส่วนที่ 1 ผ่าน, ส่วนที่ 2 ผ่านเท่าที่เป็นโค้ดของไผ่, ส่วนที่ 3 ผ่านแล้ว 11 จาก 13 ข้อ และส่วนที่ 4 ผ่านตามรอบค่าเริ่มต้น แต่ใบนี้ยังไม่ครบ
เพราะยังขาด 4 ข้อข้างบน
