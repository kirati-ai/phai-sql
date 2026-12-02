# Foreign key: สายโยงที่ไม่มีวันขาด

:: REFERENCES ผูกแถวหนึ่งไว้กับแถวของอีกตาราง และฐานข้อมูลจะดูแลไม่ให้สายนั้นชี้ไปที่ความว่างเปล่า

## REFERENCES บอกอะไร

ในร้านค้า ใบสั่งซื้อทุกใบต้องเป็นของลูกค้าสักคน ตาราง `orders` บอกเรื่องนี้ไว้ในคอลัมน์เดียว:

```sql norun
CREATE TABLE orders (
  id          INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customer(id),
  ordered     TEXT NOT NULL,
  status      TEXT NOT NULL
);
```

`REFERENCES customer(id)` ทำให้ `customer_id` เป็น **foreign key** (คีย์นอก) ค่าในคอลัมน์นี้ต้องเป็น `id` ของแถวที่มีอยู่จริงในตาราง `customer` ตารางที่ชี้ไป (`orders`) เรียกว่า **ตารางลูก** (child) ตารางที่ถูกชี้ (`customer`) เรียกว่า **ตารางแม่** (parent) ร้านของเรามีสายโยงแบบนี้ 4 สาย:

| ตารางลูก | คอลัมน์ | ตารางแม่ |
|---|---|---|
| `product` | `category_id` | `category(id)` |
| `orders` | `customer_id` | `customer(id)` |
| `order_item` | `order_id` | `orders(id)` |
| `order_item` | `product_id` | `product(id)` |

คอลัมน์ฝั่งแม่ต้องเป็น `PRIMARY KEY` หรือคอลัมน์ `UNIQUE` ค่าหนึ่งค่าจะได้เจอแถวเดียวพอดี

ถ้าไม่มีสายโยงนี้ ก็ไม่มีอะไรห้ามใบสั่งซื้อของลูกค้าหมายเลข 99 ที่ไม่มีตัวตน แล้ววันหนึ่งรายงานก็จะทำใบสั่งซื้อหายไปตอน `JOIN` หรือขึ้นลูกค้าไม่มีชื่อ foreign key หยุดความผิดพลาดตั้งแต่ตอนที่มันเกิด ไม่ใช่อีกหลายเดือนต่อมา

## มันปกป้องอะไร

ใบสั่งซื้อของลูกค้าที่ไม่มีอยู่จริง ถูกปฏิเสธ:

```sql error
INSERT INTO orders (id, customer_id, ordered, status)
VALUES (16, 99, '2026-12-01', 'paid');
```

อีกฝั่งก็ถูกปกป้องเหมือนกัน สมชาย (ลูกค้าหมายเลข 1) มีใบสั่งซื้ออยู่ ถ้าลบเขา ใบสั่งซื้อเหล่านั้นจะชี้ไปหาคนที่ไม่มีอยู่:

```sql error
DELETE FROM customer WHERE id = 1;
```

เปลี่ยน `id` ของเขาก็ทำให้ใบสั่งซื้อกำพร้าเหมือนกัน:

```sql error
UPDATE customer SET id = 100 WHERE id = 1;
```

ลูกค้าที่ยังไม่เคยสั่งซื้อไม่มีแถวลูก จึงลบได้ ลลิตา (ลูกค้าหมายเลข 10) ยังไม่เคยสั่งอะไร:

```sql
DELETE FROM customer WHERE id = 10;
```

ส่วน `NULL` ใน foreign key ใส่ได้ แปลว่า "ไม่ได้โยงกับอะไร" ไม่ใช่ "โยงกับแถวที่หายไป" สินค้าที่ยังไม่มีหมวดจึงใส่ได้ (ถ้าอยากให้ต้องโยงเสมอ ใส่ `NOT NULL` ที่คอลัมน์ อย่างที่ `orders.customer_id` มี):

```sql
INSERT INTO product (id, name, category_id, price, stock)
VALUES (13, 'Gift Card', NULL, 500, 10);
```

> [!TIP]
> ข้อความ "FOREIGN KEY constraint failed" ไม่ได้บอกว่าสายไหนขาด ให้ดูตารางที่คำสั่งนั้นแตะ และดู `REFERENCES` ของตารางเหล่านั้น ว่าค่าไหนชี้ไปที่ไม่มีอยู่ หรือแถวไหนยังมีลูกอยู่

## PRAGMA foreign_keys: เปิดหรือปิด

เรื่องที่ต้องรู้คือ **SQLite ไม่ตรวจ foreign key จนกว่าจะสั่งให้ตรวจ** และต้องสั่งทุกครั้งที่เชื่อมต่อ เพราะก่อนที่ SQLite จะมี foreign key มันทำงานแบบไม่ตรวจมาตลอด จึงคงไว้แบบนั้นเพื่อไม่ให้โปรแกรมเก่าพัง วิธีเปิดการตรวจคือ:

```sql norun
PRAGMA foreign_keys = ON;
```

คู่มือนี้เปิดไว้ให้แล้วตอนเริ่มทุกบท ถ้าอยากดูค่าปัจจุบัน ให้ถามโดยไม่ใส่ `=` (1 แปลว่าเปิด):

```sql
PRAGMA foreign_keys;
```

> [!WARN]
> ค่านี้เป็นของการเชื่อมต่อ (connection) ไม่ได้เก็บในไฟล์ โปรแกรมทุกตัวที่เปิดฐานข้อมูลต้องรัน `PRAGMA foreign_keys = ON` เองทันทีหลังเปิด ไม่อย่างนั้นสิ่งที่มันแก้จะไม่ถูกตรวจเลย และเปลี่ยนค่านี้ระหว่าง transaction ไม่ได้ ต้องรันก่อน `BEGIN`

ลองดูว่าถ้าปิดการตรวจจะเกิดอะไร ใบสั่งซื้อของลูกค้าหมายเลข 99 ผ่านไปเงียบๆ:

```sql
PRAGMA foreign_keys = OFF;
INSERT INTO orders (id, customer_id, ordered, status)
VALUES (16, 99, '2026-12-01', 'paid');
```

## หาสายที่ขาดด้วย PRAGMA foreign_key_check

ข้อมูลที่เขียนตอนปิดการตรวจ (หรือเขียนโดยโปรแกรมที่ไม่เคยเปิดมัน) อาจมีสายที่ชี้ไปที่ว่างเปล่า `PRAGMA foreign_key_check` ไล่ดูทุกตาราง แล้วบอกทุกแถวที่สายขาด:

```sql
PRAGMA foreign_key_check;
```

แต่ละแถวของผลบอกว่า ตารางลูกชื่ออะไร `rowid` ของแถวลูกคือเท่าไร ควรชี้ไปตารางแม่ไหน และเป็น foreign key ตัวที่เท่าไรของตาราง (นับจาก 0) ในที่นี้คือแถว 16 ของ `orders` ชี้ไปหา `customer` ที่ไม่มีอยู่ ถ้าอยากตรวจตารางเดียวใช้ `PRAGMA foreign_key_check(orders)`

แก้แถวนั้น เปิดการตรวจกลับ แล้วตรวจอีกรอบ ถ้าไม่มีแถวออกมา แปลว่าทุกสายยังโยงอยู่ครบ:

```sql
DELETE FROM orders WHERE id = 16;
PRAGMA foreign_keys = ON;
PRAGMA foreign_key_check;
```

> [!TIP]
> รัน `PRAGMA foreign_key_check` หลังนำเข้าข้อมูลจากที่อื่น หลังซ่อมข้อมูลครั้งใหญ่ตอนปิดการตรวจ และก่อนจะเชื่อใจไฟล์เก่า คำสั่งนี้แค่อ่าน ไม่แก้อะไรเลย

## ON DELETE และ ON UPDATE: แถวลูกจะเป็นอย่างไร

ที่ผ่านมา แม่ที่ยังมีลูกจะลบไม่ได้เลย บางครั้งเราอยากได้อย่างอื่น ซึ่ง foreign key บอกได้หลัง `ON DELETE` (เมื่อแม่ถูกลบ) และ `ON UPDATE` (เมื่อคีย์ของแม่เปลี่ยน):

| การกระทำ | แถวลูกจะเป็นอย่างไร |
|---|---|
| `NO ACTION` (ค่าเริ่มต้น) | ไม่ทำอะไร คำสั่งจะล้มถ้ามีลูกเหลืออยู่ที่ชี้ไปหาความว่างเปล่า |
| `RESTRICT` | ปฏิเสธเหมือนกัน แต่ตรวจทันที (ต่างกันเฉพาะตอนเลื่อนการตรวจ หรือ deferred) |
| `CASCADE` | ตามแม่ไป ถูกลบไปพร้อมแม่ หรือได้คีย์ใหม่ของแม่ |
| `SET NULL` | สายโยงกลายเป็น `NULL` |
| `SET DEFAULT` | สายโยงกลายเป็นค่า `DEFAULT` ของคอลัมน์ |

มาลองกับตารางของเราเอง เริ่มจากตะกร้าสินค้ากับรายการในตะกร้า รายการไม่มีความหมายถ้าไม่มีตะกร้า เมื่อตะกร้าหายไป รายการก็ควรหายไปด้วย (`CASCADE`) และถ้าตะกร้าได้หมายเลขใหม่ รายการก็ตามไป:

```sql
CREATE TABLE cart (
  id          INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customer(id)
);
CREATE TABLE cart_line (
  cart_id    INTEGER NOT NULL REFERENCES cart(id)
               ON DELETE CASCADE ON UPDATE CASCADE,
  product_id INTEGER NOT NULL REFERENCES product(id),
  qty        INTEGER NOT NULL
);
INSERT INTO cart VALUES (1, 2), (2, 5);
INSERT INTO cart_line VALUES (1, 1, 2), (1, 4, 1), (2, 8, 3);
SELECT * FROM cart_line;
```

เปลี่ยนหมายเลขตะกร้า 1 เป็น 10 รายการทั้งสองของมันตามไปด้วย:

```sql
UPDATE cart SET id = 10 WHERE id = 1;
SELECT * FROM cart_line;
```

ทีนี้ลบตะกร้า 10 คราวนี้ไม่มี error รายการของมันถูกลบไปด้วย เหลือแค่รายการของตะกร้า 2:

```sql
DELETE FROM cart WHERE id = 10;
SELECT * FROM cart_line;
```

ต่อไปคือพนักงานกับงานที่มอบหมายให้ เมื่อใครลาออก งานของเขาควรยังอยู่ แค่ไม่มีคนรับผิดชอบ (`SET NULL`):

```sql
CREATE TABLE staff (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE task (
  id       INTEGER PRIMARY KEY,
  title    TEXT NOT NULL,
  staff_id INTEGER REFERENCES staff(id) ON DELETE SET NULL
);
INSERT INTO staff VALUES (1, 'Dao'), (2, 'Ton');
INSERT INTO task VALUES (1, 'Count the stock', 1), (2, 'Clean the shelves', 2),
                        (3, 'Order more pens', 1);
DELETE FROM staff WHERE id = 1;
SELECT * FROM task;
```

งานสองชิ้นของดาวยังอยู่ รอคนมารับ (`staff_id` เป็น `NULL`) สุดท้ายคือชั้นวางกับสินค้าที่วางอยู่บนชั้น ชั้นที่ยังมีสินค้าวางอยู่ห้ามหายไป ใช้ `RESTRICT` แล้วการลบจะถูกปฏิเสธ เหมือนสายโยงของร้านเอง:

```sql
CREATE TABLE shelf (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE shelf_product (
  shelf_id   INTEGER NOT NULL REFERENCES shelf(id) ON DELETE RESTRICT,
  product_id INTEGER NOT NULL REFERENCES product(id)
);
INSERT INTO shelf VALUES (1, 'Front'), (2, 'Back');
INSERT INTO shelf_product VALUES (1, 1), (1, 7);
```

```sql error
DELETE FROM shelf WHERE id = 1;
```

ชั้น 2 ที่ว่างอยู่ลบได้:

```sql
DELETE FROM shelf WHERE id = 2;
```

> [!WARN]
> `CASCADE` แรงมาก `DELETE` คำสั่งเดียวลบแถวได้หลายตาราง รวมถึงลูกของลูกด้วย ใช้กับแถวลูกที่ไม่มีความหมายเมื่ออยู่ลำพังจริงๆ (รายการในตะกร้า รายการในใบสั่งซื้อ) ส่วนสิ่งที่มีประวัติของตัวเอง อย่างใบสั่งซื้อ ปล่อยให้ปฏิเสธตามค่าเริ่มต้นปลอดภัยกว่า ลูกค้าที่มีใบสั่งซื้อไม่ควรหายไปพร้อมใบสั่งซื้อทั้งหมด

## เลือกให้เหมาะ

- คอลัมน์ไหนชี้ไปตารางอื่น ใส่ `REFERENCES` ให้ทุกคอลัมน์ เขียนเพิ่มไม่กี่คำแต่รักษาข้อมูลได้
- ใส่ `NOT NULL` ที่สายโยงเมื่อมันต้องมีเสมอ (ใบสั่งซื้อต้องมีลูกค้า) ปล่อยให้เป็น `NULL` ได้เมื่อ "ยังไม่มี" เป็นคำตอบที่มีจริง (สินค้าที่ยังไม่ได้จัดหมวด)
- เลือกการกระทำตามความหมาย เป็นส่วนหนึ่งของแม่ใช้ `CASCADE` อยู่ลำพังได้ใช้ `SET NULL` ห้ามเสียแม่ใช้ค่าเริ่มต้น (หรือ `RESTRICT`)
- สร้าง index ที่คอลัมน์ของตารางลูก (บทที่ 25) ทุกครั้งที่ลบแม่หรือเปลี่ยนคีย์ของแม่ ฐานข้อมูลต้องหาลูกของมัน ถ้าไม่มี index ก็ต้องอ่านตารางลูกทั้งตารางทุกครั้ง

> [!TRY]
> 1. ลูกค้าคนไหนบ้างที่ไม่มีใบสั่งซื้อ จึงลบได้โดยไม่มี error (ใช้ `NOT EXISTS`)
> 2. สร้างตาราง `album (id, title)` กับ `photo (id, album_id, file)` ให้ลบอัลบั้มแล้วรูปในอัลบั้มหายไปด้วย ใส่อัลบั้มหนึ่งอัลบั้มกับรูปสองรูป ลบอัลบั้ม แล้วนับว่าเหลือรูปกี่รูป
> 3. รันคำสั่งที่บอกทุกสายที่ขาดในฐานข้อมูล ตอนนี้ได้อะไร

```sql answer
SELECT id, name FROM customer AS c
WHERE NOT EXISTS (SELECT 1 FROM orders AS o WHERE o.customer_id = c.id);

CREATE TABLE album (id INTEGER PRIMARY KEY, title TEXT NOT NULL);
CREATE TABLE photo (
  id       INTEGER PRIMARY KEY,
  album_id INTEGER NOT NULL REFERENCES album(id) ON DELETE CASCADE,
  file     TEXT NOT NULL
);
INSERT INTO album VALUES (1, 'Opening day');
INSERT INTO photo VALUES (1, 1, 'shop.jpg'), (2, 1, 'cake.jpg');
DELETE FROM album WHERE id = 1;
SELECT COUNT(*) FROM photo;

PRAGMA foreign_key_check;
```
