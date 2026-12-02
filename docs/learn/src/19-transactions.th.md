# Transaction: ทั้งหมดหรือไม่มีเลย

:: การเปลี่ยนข้อมูลบางอย่างต้องไปด้วยกัน ถ้าไม่สำเร็จครบทุกอย่าง ก็ต้องไม่เกิดขึ้นเลยสักอย่าง transaction คือวิธีบอกฐานข้อมูลว่าอะไรบ้างที่ต้องไปด้วยกัน

## ทำไมการเปลี่ยนข้อมูลต้องไปด้วยกัน

ลองนึกว่าเกิดอะไรขึ้นเมื่อลูกค้าสั่งซื้อ ร้านต้อง:

1. เพิ่มใบสั่งซื้อลงใน `orders`
2. เพิ่มสินค้าแต่ละรายการที่สั่งลงใน `order_item`
3. หักจำนวนที่ขายไปออกจาก `stock` ของสินค้าแต่ละชิ้น

นี่คือหลายคำสั่ง สมมุติว่าไฟดับหลังข้อ 2 จะมีใบสั่งซื้อ แต่ `stock` ยังนับของที่ขายไปแล้วอยู่ หรือข้อ 2 พังกลางทาง ได้ใบสั่งซื้อที่มีรายการแค่ครึ่งเดียว ไม่ว่าแบบไหน ข้อมูลก็ไม่ตรงกับความจริงอีกต่อไป และอาจไม่มีใครรู้ตัวไปอีกหลายสัปดาห์

ตัวอย่างในตำราคือการโอนเงิน การถอน 500 บาทจากบัญชีหนึ่งกับการฝากเข้าอีกบัญชีหนึ่ง ต้องเกิดทั้งคู่หรือไม่เกิดเลย เงินต้องไม่หายไประหว่างทาง และต้องไม่งอกขึ้นมาสองเท่า

**transaction** คือการรวมหลายคำสั่งเป็นหนึ่งหน่วย ฐานข้อมูลจะทำให้เกิดครบทุกคำสั่ง หรือไม่เกิดเลยสักคำสั่ง ไม่มีครึ่งๆ กลางๆ

## BEGIN และ COMMIT

`BEGIN` เริ่ม transaction คำสั่งหลังจากนั้นจะถูกแยกเก็บไว้ ยังไม่เป็นของจริง `COMMIT` ทำให้ทั้งหมดเป็นของจริงพร้อมกันในทีเดียว ลูกค้าเลข 9 สั่งกาแฟ 2 แก้ว กับมันฝรั่งทอด 3 ห่อ:

```sql
SELECT id, name, stock FROM product WHERE id IN (1, 7);
```

```sql
BEGIN;
INSERT INTO orders (id, customer_id, ordered, status) VALUES (16, 9, '2026-12-01', 'paid');
INSERT INTO order_item (order_id, product_id, qty, price) VALUES (16, 1, 2, 55), (16, 7, 3, 25);
UPDATE product SET stock = stock - 2 WHERE id = 1;
UPDATE product SET stock = stock - 3 WHERE id = 7;
COMMIT;
```

```sql
SELECT id, name, stock FROM product WHERE id IN (1, 7);
SELECT * FROM order_item WHERE order_id = 16;
```

กาแฟจาก 120 เหลือ 118 มันฝรั่งทอดจาก 200 เหลือ 197 ใบสั่งซื้อกับรายการทั้งสองก็อยู่ครบ ทุกอย่างเกิดขึ้นพร้อมกัน

แล้วคำสั่งในบทก่อนๆ ที่ไม่มี `BEGIN` ล่ะ ฐานข้อมูลจะห่อแต่ละคำสั่งไว้ใน transaction ของมันเอง และทำให้เป็นของจริงทันทีที่คำสั่งจบ เรียกว่า **autocommit** นี่คือเหตุผลที่ในบทที่ 16 การ `INSERT` หลายแถวที่มีแถวผิดอยู่แถวเดียว จึงไม่เพิ่มอะไรเลย เพราะคำสั่งนั้นคือ transaction เล็กๆ หนึ่งอัน

## ROLLBACK: ยกเลิกทั้งหมด

`ROLLBACK` จบ transaction อีกแบบ คือทุกอย่างตั้งแต่ `BEGIN` ถูกยกเลิก เหมือนไม่เคยเกิดขึ้น นี่คือราคาเครื่องเขียนก่อนเริ่ม:

```sql
SELECT id, name, price FROM product WHERE category_id = 4;
```

มีคนเผลอขึ้นราคาเป็นสองเท่าใน transaction ข้างใน transaction เราเห็นการเปลี่ยนแปลงนั้น:

```sql
BEGIN;
UPDATE product SET price = price * 2 WHERE category_id = 4;
SELECT id, name, price FROM product WHERE category_id = 4;
```

เห็นว่าผิดก่อน `COMMIT` พอสั่ง `ROLLBACK` ราคาก็กลับเป็นเหมือนเดิม:

```sql
ROLLBACK;
SELECT id, name, price FROM product WHERE category_id = 4;
```

นี่คือตาข่ายนิรภัยที่บทที่ 17 สัญญาไว้ ก่อน `UPDATE` หรือ `DELETE` ครั้งใหญ่ ให้ `BEGIN` ก่อน แก้ แล้วดูด้วย `SELECT` ถ้าถูกต้องก็ `COMMIT` ถ้าไม่ถูกก็ `ROLLBACK`

ถ้ามีคำสั่งหนึ่งผิดพลาดกลาง transaction ฐานข้อมูลจะยกเลิก **เฉพาะคำสั่งนั้น** แต่ transaction ยังเปิดอยู่ จะทำอะไรต่อเป็นเรื่องของเรา (หรือของโปรแกรม) ตัวอย่างนี้เริ่มใบสั่งซื้อใหม่ แล้วรายการหนึ่งอ้างถึงสินค้าที่ไม่มีอยู่:

```sql
BEGIN;
INSERT INTO orders (id, customer_id, ordered, status) VALUES (17, 10, '2026-12-01', 'paid');
```

```sql error
INSERT INTO order_item (order_id, product_id, qty, price) VALUES (17, 99, 1, 10);
```

ใบสั่งซื้อที่ไม่มีรายการไม่ควรค้างอยู่ จึงยกเลิกทั้งหมด:

```sql
ROLLBACK;
SELECT count(*) FROM orders WHERE id = 17;
```

ได้ 0 ใบสั่งซื้อที่ 17 หายไปพร้อมกับส่วนที่เหลือ

> [!WARN]
> โปรแกรมต้องจบทุก transaction ที่เริ่มไว้ ด้วย `COMMIT` หรือ `ROLLBACK` เสมอ transaction ที่ค้างไว้ทำให้คนอื่นไม่เห็นการเปลี่ยนแปลง และ (ดูหัวข้อสุดท้าย) อาจทำให้คนอื่นเขียนข้อมูลไม่ได้ ถ้าโปรแกรมจบหรือปิดการเชื่อมต่อก่อน `COMMIT` ฐานข้อมูลจะยกเลิกการเปลี่ยนแปลงนั้นให้

## SAVEPOINT: ยกเลิกแค่บางส่วน

บางครั้งเราอยากยกเลิกแค่ไม่กี่ขั้นสุดท้าย ไม่ใช่ทั้ง transaction `SAVEPOINT ชื่อ` คือการปักหมุดไว้ `ROLLBACK TO ชื่อ` คือย้อนกลับไปที่หมุดนั้นโดยเก็บสิ่งที่ทำก่อนหน้าไว้ ส่วน `RELEASE ชื่อ` คือถอนหมุดออกและเก็บทุกอย่างไว้

```sql
BEGIN;
UPDATE product SET price = price + 5 WHERE category_id = 1;
SAVEPOINT before_snacks;
UPDATE product SET price = price + 5 WHERE category_id = 3;
SELECT id, name, price FROM product WHERE category_id IN (1, 3);
```

ทั้งเครื่องดื่มและขนมขึ้นราคา 5 บาท แต่ปรากฏว่าขนมควรคงราคาเดิม:

```sql
ROLLBACK TO before_snacks;
RELEASE before_snacks;
COMMIT;
SELECT id, name, price FROM product WHERE category_id IN (1, 3);
```

เครื่องดื่มได้ราคาใหม่ ขนมกลับเป็นราคาเดิม `ROLLBACK TO` ไม่ได้จบ transaction หลังจากนั้นยังแก้อะไรต่อได้ แล้วค่อย `COMMIT` หรือ `ROLLBACK` ตามปกติ savepoint ซ้อนกันได้หลายชั้น แต่ละอันมีชื่อของตัวเอง

## ACID แบบภาษาคน

คำสัญญาของ transaction มักเรียกว่า **ACID** ตามตัวอักษรแรกของคำภาษาอังกฤษสี่คำ:

| ตัวอักษร | คำ | ความหมายสำหรับร้านของเรา |
|---|---|---|
| A | Atomicity (ทำครบหรือไม่ทำเลย) | transaction เกิดครบทุกคำสั่ง หรือไม่เกิดเลย ไม่มีใบสั่งซื้อที่ขาดรายการ |
| C | Consistency (ถูกกฎเสมอ) | กฎของตาราง (`NOT NULL`, `UNIQUE`, foreign key...) ยังเป็นจริงหลังทุก transaction |
| I | Isolation (ไม่เห็นงานที่ยังไม่เสร็จ) | คนอื่นไม่เห็นการเปลี่ยนแปลงของ transaction จนกว่าจะ `COMMIT` เขาเห็นข้อมูลแบบก่อนเปลี่ยน |
| D | Durability (บันทึกแล้วไม่หาย) | พอ `COMMIT` บอกว่าเสร็จ ข้อมูลก็อยู่บนดิสก์แล้ว ไฟดับวินาทีต่อมาก็ไม่หาย |

phai-sql รักษาทั้งสี่ข้อแบบเดียวกับ SQLite และไฟล์ของมันคือไฟล์ SQLite transaction ที่ค้างครึ่งทางเพราะไฟดับ จะถูกยกเลิกในครั้งถัดไปที่เปิดไฟล์ ไม่ว่าจะเปิดด้วยโปรแกรมไหน

## เขียนได้ทีละคน

หลายคนอ่านฐานข้อมูลพร้อมกันได้ แต่ **เขียนได้ทีละ transaction** ถ้า transaction ที่สองอยากเขียนตอนที่อันแรกยังเขียนอยู่ มันต้องรอให้อันแรกเสร็จก่อน (ฐานข้อมูลถือ **lock** ไว้ เหมือนป้าย "ไม่ว่าง" หน้าประตู) ถ้ารอนานเกินไปจะได้ error `database is locked` นี่คือเหตุผลหลักที่ transaction ควรสั้น `BEGIN` แก้ แล้ว `COMMIT` อย่ารอให้คนกดปุ่มอะไรอยู่ระหว่างทาง

ไฟล์ฐานข้อมูลเก็บการเปลี่ยนแปลงได้สองแบบ เรียกว่า **journal mode**:

- **rollback journal** (ค่าเริ่มต้น): ก่อนหน้าใดในไฟล์จะเปลี่ยน สำเนาของหน้าเดิมจะถูกเก็บไว้ในไฟล์ข้างๆ เพื่อย้อนกลับได้ ระหว่างที่มีคน commit ผู้อ่านต้องรอครู่หนึ่ง
- **WAL** (write-ahead log) เปิดด้วย `PRAGMA journal_mode = WAL`: การเปลี่ยนแปลงใหม่ถูกเขียนลงไฟล์ข้างๆ ก่อน แล้วค่อยย้ายเข้าฐานข้อมูลทีหลัง ผู้อ่านอ่านข้อมูลที่ commit ล่าสุดต่อไปได้ระหว่างที่มีคนเขียน การอ่านกับการเขียนจึงไม่ขวางกัน โปรแกรมที่มีผู้อ่านมากมักเลือก WAL

phai-sql ทำได้ทั้งสองแบบเหมือน SQLite แต่ไม่ว่าแบบไหน ก็ยังเขียนได้ทีละคน

> [!TRY]
> 1. ใน transaction ให้ลบใบสั่งซื้อที่ 2 กับรายการของมัน (ลบรายการก่อน) ดูว่าหายไปแล้ว จากนั้น `ROLLBACK` แล้วดูว่ากลับมา
> 2. เริ่ม transaction เพิ่ม `stock` ของสินค้าทุกชิ้นอีก 10 ปักหมุด savepoint แล้วตั้ง `stock` ของทุกชิ้นเป็น 0 ย้อนกลับไปที่หมุด แล้ว commit สุดท้ายปากกา (`id` 11) เหลือกี่ด้าม

```sql answer
BEGIN;
DELETE FROM order_item WHERE order_id = 2;
DELETE FROM orders WHERE id = 2;
SELECT count(*) FROM orders WHERE id = 2;
ROLLBACK;
SELECT count(*) FROM orders WHERE id = 2;
BEGIN;
UPDATE product SET stock = stock + 10;
SAVEPOINT s1;
UPDATE product SET stock = 0;
ROLLBACK TO s1;
COMMIT;
SELECT id, name, stock FROM product WHERE id = 11;
```
