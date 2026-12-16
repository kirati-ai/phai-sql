# ความปลอดภัย · Security

## แจ้งช่องโหว่ / Reporting a vulnerability

**อย่าเปิด issue สาธารณะ** ใช้ปุ่ม **Report a vulnerability** ในแท็บ Security ของ repository นี้
(GitHub private vulnerability reporting) เรื่องจะเห็นแค่ผู้ดูแลจนกว่าตัวแก้จะออก

**Do not open a public issue.** Use **Report a vulnerability** in this repository's Security tab
(GitHub private vulnerability reporting): only the maintainers see it until a fix is out.

บอกเรามาด้วย / Please include:
- รุ่นของ phai-sql และ OS / the phai-sql version and OS
- วิธีทำให้เกิดที่สั้นที่สุด / the shortest way to show it (คำสั่ง SQL ไฟล์ฐานข้อมูล หรือแพ็กเก็ตของ MySQL ที่สั้นที่สุด / the shortest SQL, database file or MySQL packet)
- ผลที่เกิด / what it lets an attacker do (อ่านข้อมูลที่ไม่มีสิทธิ์ ข้ามการเข้ารหัสของไฟล์ ทำให้ server ล่ม เข้าระบบโดยไม่มีรหัสผ่าน ... / data read without the right, a file's encryption bypassed, the server crashed, a login without the password ...)

## สิ่งที่เราสัญญา / What we promise (ร่าง รอเจ้านายยืนยัน · draft)

| | |
|---|---|
| ตอบรับว่าได้เรื่องแล้ว / first answer | ภายใน 3 วัน / within 3 days |
| บอกว่ารับเป็นช่องโหว่หรือไม่ / confirmed or not | ภายใน 7 วัน / within 7 days |
| ตัวแก้สำหรับเรื่องร้ายแรง / a fix for a critical one | ภายใน 14 วัน / within 14 days |
| ตัวแก้สำหรับเรื่องอื่น / a fix for the others | ในรุ่นถัดไป / in the next release |

ตัวแก้ เทสต์ที่โจมตีช่องนั้น และรุ่นใหม่ ออกพร้อมกัน ผู้แจ้งได้ชื่อในบันทึกรุ่น ถ้าต้องการ

The fix, a test that attacks the hole, and a new release come out together. Reporters are thanked
in the release notes if they wish.

## รุ่นที่ได้รับการแก้ / Supported versions

ก่อน 1.0 แก้เฉพาะรุ่นล่าสุด / Before 1.0, only the latest release gets fixes.

## สิ่งที่ทำอยู่แล้ว / What is already done

ดู docs/cert/server.md และ docs/cert/engine.md: ขีดจำกัดของทุกอย่างที่อ่านจากเครือข่ายและจากไฟล์ fuzz ของตัวอ่านทุกตัว และคำตอบเหมือนกันทั้งรหัสผ่านผิดและชื่อที่ไม่มี

See docs/cert/server.md and docs/cert/engine.md: limits on all that is read from the network and from files, fuzzing of every reader, and the same answer for a wrong password and an unknown user.
