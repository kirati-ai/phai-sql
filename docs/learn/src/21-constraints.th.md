# Constraint: กฎที่รักษาข้อมูลให้ถูกต้อง

:: ตารางมีกฎที่ทุกแถวต้องทำตามได้ อะไรห้ามว่าง อะไรห้ามซ้ำ อะไรต้องเป็นจริง ฐานข้อมูลตรวจกฎทุกครั้งที่ข้อมูลเปลี่ยน ไม่ว่าโปรแกรมไหนเป็นคนเปลี่ยน

โปรแกรมตรวจข้อมูลก่อนเขียนเองก็ได้ แต่ส่วนใหญ่มีมากกว่าหนึ่งโปรแกรม และคนก็พลาดกันได้ กฎที่เขียนไว้ในตาราง (เรียกว่า **constraint**) ฐานข้อมูลตรวจเอง ทุก `INSERT` และ `UPDATE` ไม่ว่ามาจากที่ไหน แถวที่ผิดกฎจะถูกปฏิเสธพร้อม error อย่างที่เห็นในบทที่ 16 บทนี้จะไล่ดูกฎทีละแบบ ส่วน foreign key ซึ่งเป็นกฎระหว่างตาราง มีบทที่ 22 ของมันเอง

## PRIMARY KEY และ rowid

**คีย์หลัก** (primary key) คือสิ่งที่แยกแถวหนึ่งออกจากแถวอื่นทั้งหมด ห้ามมีสองแถวที่คีย์หลักเหมือนกัน ตารางของร้านใช้ตัวเลขตัวเดียว `id INTEGER PRIMARY KEY` แต่คีย์หลักจะเป็นหลายคอลัมน์รวมกันก็ได้ ใน `order_item` คีย์หลักคือ `(order_id, product_id)` ใบสั่งซื้อหนึ่งใบจึงมีสินค้าเดียวกันสองบรรทัดไม่ได้:

```sql error
INSERT INTO order_item (order_id, product_id, qty, price) VALUES (1, 1, 3, 55);
```

เบื้องหลัง ตารางทุกตารางของ SQLite (ยกเว้นที่สร้างแบบ `WITHOUT ROWID`) มีเลขซ่อนอยู่ประจำแต่ละแถว เรียกว่า **rowid** และเก็บแถวเรียงตาม rowid คอลัมน์ที่ประกาศว่า `INTEGER PRIMARY KEY` ตรงตัวแบบนี้ ไม่ใช่คอลัมน์แยกต่างหาก แต่คือ rowid ในชื่ออื่น นี่คือเหตุผลที่มันได้เลขเองอัตโนมัติ (บทที่ 16) และการหาแถวด้วยคอลัมน์นี้เร็วที่สุดเท่าที่จะเร็วได้:

```sql
SELECT rowid, id, name FROM category;
```

สองคอลัมน์แรกเป็นเลขเดียวกัน แม้แต่หัวคอลัมน์ของ `rowid` ก็ออกมาเป็น `id` เพราะมันคือคอลัมน์เดียวที่มีสองชื่อ

> [!WARN]
> `PRIMARY KEY` ที่ไม่ใช่ `INTEGER PRIMARY KEY` ยอมให้ใส่ `NULL` ได้ เป็นนิสัยเก่าของ SQLite ที่เก็บไว้ให้โปรแกรมเก่ายังทำงานได้ ให้เขียน `NOT NULL` กำกับไว้ด้วย:
>
> `code TEXT NOT NULL PRIMARY KEY`
>
> (ในตาราง `STRICT` บทที่ 20 คีย์หลักเป็น `NOT NULL` เสมอ)

ดูนิสัยเก่านี้ในตารางรหัสส่วนลด ที่มีคีย์หลักเป็นข้อความ:

```sql
CREATE TABLE coupon (
  code    TEXT PRIMARY KEY,
  percent INTEGER
);
INSERT INTO coupon (code, percent) VALUES (NULL, 10), (NULL, 20);
SELECT * FROM coupon;
```

ได้สองแถวที่ไม่มีรหัสเลย และไม่มีทางหาเจอด้วยรหัสได้อีก

## AUTOINCREMENT: เลขที่ไม่ถูกใช้ซ้ำ

ถ้าไม่เขียนอะไรเพิ่ม `INTEGER PRIMARY KEY` ของแถวใหม่คือเลขที่มากที่สุดในตารางบวกหนึ่ง ดังนั้นเมื่อแถวสุดท้ายถูกลบ แถวถัดไปจะได้เลขเดิมของมันกลับมาใช้ ลองดูกับตารางบัตรคิว:

```sql
CREATE TABLE ticket (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
INSERT INTO ticket (name) VALUES ('Somchai'), ('Malee'), ('Anan');
DELETE FROM ticket WHERE id = 3;
INSERT INTO ticket (name) VALUES ('Pim');
SELECT * FROM ticket;
```

พิมได้เลข 3 ซึ่งเป็นเลขเดิมของอนันต์ ถ้าเขียน `AUTOINCREMENT` ต่อท้าย `INTEGER PRIMARY KEY` ฐานข้อมูลจะจำเลขที่มากที่สุดที่เคยให้ไป (ในตารางเล็กๆ ชื่อ `sqlite_sequence`) เลขที่เคยให้แล้วจะไม่ถูกให้อีก:

```sql
CREATE TABLE ticket2 (
  id   INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL
);
INSERT INTO ticket2 (name) VALUES ('Somchai'), ('Malee'), ('Anan');
DELETE FROM ticket2 WHERE id = 3;
INSERT INTO ticket2 (name) VALUES ('Pim');
SELECT * FROM ticket2;
```

พิมได้เลข 4 ใช้ `AUTOINCREMENT` เมื่อเลขนั้นออกไปนอกฐานข้อมูล และต้องหมายถึงสิ่งเดิมตลอดไป เช่น เลขที่ใบแจ้งหนี้ ใบเสร็จ เลขที่พิมพ์ลงกระดาษหรือส่งไปให้ระบบอื่น นอกจากนั้นไม่จำเป็น เพราะมันเพิ่มงานเล็กน้อยทุกครั้งที่ `INSERT` และ SQLite เองก็แนะนำว่าอย่าใส่ถ้าไม่จำเป็น

## NOT NULL และ DEFAULT

`NOT NULL` บอกว่าคอลัมน์นี้ต้องมีค่า `DEFAULT` คือค่าที่แถวจะได้เมื่อ `INSERT` ไม่ได้ให้ค่าคอลัมน์นั้น ตารางสมาชิกบัตรสะสมแต้มของร้าน:

```sql
CREATE TABLE member (
  id     INTEGER PRIMARY KEY,
  name   TEXT NOT NULL,
  level  TEXT NOT NULL DEFAULT 'silver',
  points INTEGER NOT NULL DEFAULT 0,
  joined TEXT NOT NULL DEFAULT CURRENT_DATE,
  email  TEXT UNIQUE
);
INSERT INTO member (name) VALUES ('Somchai');
SELECT id, name, level, points, joined = date('now') AS joined_today, email FROM member;
```

เราให้แค่ชื่อ ระดับ แต้ม และวันที่สมัคร มาจากค่าเริ่มต้น (`CURRENT_DATE` คือวันนี้ คำนวณตอนเพิ่มแถว) ส่วน `email` ไม่มีค่าเริ่มต้นจึงเป็น `NULL` ค่าเริ่มต้นจะเป็นค่าตายตัว เป็น `CURRENT_DATE`, `CURRENT_TIME`, `CURRENT_TIMESTAMP` หรือนิพจน์อะไรก็ได้ในวงเล็บ เช่น `DEFAULT (date('now', '+30 days'))`

สมาชิกที่ไม่มีชื่อจะถูกปฏิเสธ:

```sql error
INSERT INTO member (level) VALUES ('gold');
```

> [!WARN]
> ค่าเริ่มต้นใช้เฉพาะเมื่อ **ไม่เขียน** คอลัมน์นั้นเลย การเขียน `NULL` ลงไปไม่ใช่การละไว้ แต่คือการขอให้เป็น `NULL` และ `NOT NULL` จะปฏิเสธ

```sql error
INSERT INTO member (name, level) VALUES ('Malee', NULL);
```

## UNIQUE: ห้ามซ้ำ

`UNIQUE` บอกว่าห้ามมีสองแถวที่ค่าในคอลัมน์นี้เหมือนกัน ตาราง `member` ข้างบนมี `email TEXT UNIQUE` สมาชิกสองคนจึงใช้อีเมลเดียวกันไม่ได้:

```sql
INSERT INTO member (name, email) VALUES ('Anan', 'anan@example.com');
```

```sql error
INSERT INTO member (name, email) VALUES ('Anan W.', 'anan@example.com');
```

กฎนี้ถือว่า `NULL` คือ "ไม่รู้" และสิ่งที่ไม่รู้สองอย่างไม่ถือว่าเท่ากัน คอลัมน์ `UNIQUE` จึงมี `NULL` ได้หลายแถว สมชายยังไม่มีอีเมล สมาชิกคนถัดไปก็ไม่มี:

```sql
INSERT INTO member (name) VALUES ('Pim');
SELECT id, name, email FROM member;
```

`UNIQUE` ครอบหลายคอลัมน์รวมกันได้ โดยเขียนต่อจากคอลัมน์ทั้งหมด แบบนี้จะนับว่าซ้ำก็ต่อเมื่อ **ทุกคอลัมน์** เหมือนกันพร้อมกัน ตัวอย่างคือรายการราคาทุนที่ผู้ขายส่งแต่ละรายคิดกับสินค้าแต่ละชิ้น ผู้ขายส่งรายหนึ่งมีสินค้าหลายชิ้น สินค้าชิ้นหนึ่งก็มีผู้ขายส่งหลายราย แต่ผู้ขายส่งรายหนึ่งให้ราคาสินค้าชิ้นหนึ่งได้ราคาเดียว:

```sql
CREATE TABLE supplier_price (
  supplier   TEXT NOT NULL,
  product_id INTEGER NOT NULL,
  cost       REAL NOT NULL,
  UNIQUE (supplier, product_id)
);
INSERT INTO supplier_price (supplier, product_id, cost) VALUES
  ('Doi Coffee Co.', 1, 30), ('Doi Coffee Co.', 2, 25), ('Hill Farm', 1, 32);
```

```sql error
INSERT INTO supplier_price (supplier, product_id, cost) VALUES ('Hill Farm', 1, 31);
```

## CHECK: อะไรก็ได้ที่ต้องเป็นจริง

`CHECK (เงื่อนไข)` รับเงื่อนไขอะไรก็ได้เหมือน `WHERE` และปฏิเสธแถวที่เงื่อนไขเป็นเท็จ โปรโมชันของร้านลดได้ตั้งแต่ 1 ถึง 90 เปอร์เซ็นต์ และวันจบต้องไม่มาก่อนวันเริ่ม:

```sql
CREATE TABLE promo (
  id      INTEGER PRIMARY KEY,
  name    TEXT NOT NULL,
  percent INTEGER NOT NULL CHECK (percent BETWEEN 1 AND 90),
  ends    TEXT NOT NULL,
  starts  TEXT NOT NULL,
  CONSTRAINT dates_in_order CHECK (starts <= ends)
);
INSERT INTO promo (name, percent, starts, ends) VALUES ('Coffee week', 15, '2026-12-01', '2026-12-07');
```

```sql error
INSERT INTO promo (name, percent, starts, ends) VALUES ('Everything free', 100, '2026-12-01', '2026-12-02');
```

ข้อความ error ยกเงื่อนไขที่ไม่ผ่านมาให้ดู กฎที่ใช้หลายคอลัมน์เขียนต่อจากคอลัมน์ทั้งหมด และ `CONSTRAINT ชื่อ` ตั้งชื่อให้กฎได้ แล้ว error จะแสดงชื่อนั้นแทน:

```sql error
INSERT INTO promo (name, percent, starts, ends) VALUES ('Back to front', 10, '2026-12-31', '2026-12-01');
```

กฎถูกตรวจตอน `UPDATE` ด้วย ไม่ใช่แค่ตอน `INSERT`:

```sql error
UPDATE promo SET percent = percent * 10;
```

> [!NOTE]
> `CHECK` ปฏิเสธแถวเฉพาะเมื่อเงื่อนไขเป็น **เท็จ** ถ้าเงื่อนไขได้ `NULL` (ไม่รู้) แถวนั้นผ่าน `CHECK (percent BETWEEN 1 AND 90)` จึงปล่อยให้ `percent` ที่เป็น `NULL` ผ่านไปได้ นี่คือเหตุผลที่ `percent` ในตารางนี้มี `NOT NULL` ด้วย

## คอลัมน์ที่คำนวณเอง (generated column)

**generated column** คือคอลัมน์ที่คำนวณจากคอลัมน์อื่นในแถวเดียวกันโดยอัตโนมัติ ไม่มีใครเขียนค่าลงไป เขียนว่า `GENERATED ALWAYS AS (นิพจน์)` หรือสั้นๆ ว่า `AS (นิพจน์)`:

```sql
CREATE TABLE sale_line (
  product  TEXT NOT NULL,
  qty      INTEGER NOT NULL,
  price    REAL NOT NULL,
  discount REAL NOT NULL DEFAULT 0,
  total    REAL GENERATED ALWAYS AS (qty * price - discount) VIRTUAL,
  code     TEXT AS (upper(substr(product, 1, 3))) STORED
);
INSERT INTO sale_line (product, qty, price, discount) VALUES ('Coffee', 2, 55, 10), ('Pen', 10, 15, 0);
SELECT * FROM sale_line;
```

เราไม่เคยให้ค่า `total` กับ `code` แต่ทุกแถวมี และมันตามแถวไปเสมอ แก้ `qty` แล้ว `total` ก็เปลี่ยนตาม:

```sql
UPDATE sale_line SET qty = 3 WHERE product = 'Coffee';
SELECT product, qty, total FROM sale_line;
```

- **`VIRTUAL`** (ค่าเริ่มต้น): คำนวณใหม่ทุกครั้งที่อ่านแถว ไม่กินที่บนดิสก์
- **`STORED`**: คำนวณตอนเขียนแถวแล้วเก็บไว้ในไฟล์ อ่านเร็วกว่า แต่ไฟล์ใหญ่ขึ้นเล็กน้อย

ใส่ค่าลงคอลัมน์ที่คำนวณเองไม่ได้:

```sql error
INSERT INTO sale_line (product, qty, price, total) VALUES ('Tea', 1, 45, 45);
```

## สรุปข้อความ error

| กฎ | หมายความว่า | error เมื่อทำผิดกฎ |
|---|---|---|
| `PRIMARY KEY` | ห้ามมีสองแถวเหมือนกัน | `UNIQUE constraint failed: ตาราง.คอลัมน์` |
| `NOT NULL` | ต้องมีค่า | `NOT NULL constraint failed: ตาราง.คอลัมน์` |
| `UNIQUE` | ห้ามซ้ำ (`NULL` ซ้ำได้) | `UNIQUE constraint failed: ตาราง.คอลัมน์` |
| `CHECK` | เงื่อนไขต้องไม่เป็นเท็จ | `CHECK constraint failed: เงื่อนไขหรือชื่อกฎ` |
| ชนิดใน `STRICT` | ค่าต้องเป็นชนิดของคอลัมน์ | `cannot store TEXT value in INTEGER column ตาราง.คอลัมน์` |
| `FOREIGN KEY` | ต้องชี้ไปที่แถวที่มีอยู่จริง (บทที่ 22) | `FOREIGN KEY constraint failed` |

อ่าน error ให้ดี มันบอกชื่อตารางกับคอลัมน์ หรือเงื่อนไข ที่ถูกละเมิด

> [!TRY]
> 1. สร้างตาราง `review` มี `id` เป็น rowid, `product_id` และ `customer_id` ที่ต้องมีค่า, `stars` ที่ต้องอยู่ระหว่าง 1 ถึง 5 และ `comment` ที่ว่างได้ ลูกค้าคนหนึ่งรีวิวสินค้าชิ้นหนึ่งได้ครั้งเดียว
> 2. เพิ่มรีวิว 5 ดาวของสินค้าเลข 1 โดยลูกค้าเลข 2 ไม่มีความเห็น แล้วดูผล
> 3. สร้างตาราง `price_tag` มี `price REAL NOT NULL` และคอลัมน์ที่คำนวณเองชื่อ `with_vat` คือราคาบวก 7% ปัดเป็นทศนิยม 2 ตำแหน่ง เพิ่มราคา 55 แล้วดู `with_vat`

```sql answer
CREATE TABLE review (
  id          INTEGER PRIMARY KEY,
  product_id  INTEGER NOT NULL,
  customer_id INTEGER NOT NULL,
  stars       INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5),
  comment     TEXT,
  UNIQUE (product_id, customer_id)
);
INSERT INTO review (product_id, customer_id, stars) VALUES (1, 2, 5);
SELECT * FROM review;
CREATE TABLE price_tag (
  price    REAL NOT NULL,
  with_vat REAL AS (round(price * 1.07, 2))
);
INSERT INTO price_tag (price) VALUES (55);
SELECT * FROM price_tag;
```
