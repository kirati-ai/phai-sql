# ALTER TABLE: แก้ตารางที่มีข้อมูลอยู่แล้ว

:: เพิ่ม เปลี่ยนชื่อ และลบคอลัมน์ เปลี่ยนชื่อตาราง และวิธีที่ปลอดภัยสำหรับการเปลี่ยนแปลงอย่างอื่นทั้งหมด

## ตารางเปลี่ยนไปตามร้านที่โตขึ้น

ตารางไม่ค่อยถูกต้องตลอดไป วันหนึ่งร้านเริ่มส่งใบเสร็จทางอีเมล ก็ต้องมีคอลัมน์ `email` บางคอลัมน์ตั้งชื่อไว้ไม่ชัด บางคอลัมน์เลิกใช้แล้ว `ALTER TABLE` แก้ตาราง **โดยแถวที่มีอยู่ไม่หาย** ใน SQLite (และ Phai SQL) มันทำได้ 4 อย่าง:

| คำสั่ง | ทำอะไร |
|---|---|
| `ALTER TABLE t ADD COLUMN ...` | เพิ่มคอลัมน์ต่อท้าย |
| `ALTER TABLE t RENAME TO new_name` | เปลี่ยนชื่อตาราง |
| `ALTER TABLE t RENAME COLUMN a TO b` | เปลี่ยนชื่อคอลัมน์ |
| `ALTER TABLE t DROP COLUMN c` | ลบคอลัมน์พร้อมข้อมูลในคอลัมน์นั้น |

ส่วนเรื่องอื่น (ชนิดของคอลัมน์ `NOT NULL` `CHECK` ค่าเริ่มต้น) เปลี่ยนด้วยสูตรท้ายบทนี้

## ADD COLUMN

เพิ่มคอลัมน์เก็บอีเมลของลูกค้า:

```sql
ALTER TABLE customer ADD COLUMN email TEXT;
SELECT id, name, email FROM customer LIMIT 3;
```

คอลัมน์ใหม่ต่อท้ายตาราง และแถวเดิมทุกแถวได้ค่าเริ่มต้นของมัน ในที่นี้คือ `NULL` เพราะเราไม่ได้กำหนดไว้ ถ้าใส่ `DEFAULT` แถวเดิมก็จะได้ค่านั้นแทน ลองให้สินค้าทุกชิ้นเริ่มต้นเป็น "วางขาย" (1):

```sql
ALTER TABLE product ADD COLUMN on_sale INTEGER NOT NULL DEFAULT 1;
SELECT id, name, on_sale FROM product LIMIT 3;
```

กฎของ ADD COLUMN มาจากเรื่องนี้ แถวเดิมต้องมีค่า คอลัมน์บางแบบจึงเพิ่มด้วยวิธีนี้ไม่ได้

คอลัมน์ `NOT NULL` ต้องมีค่าเริ่มต้นที่ไม่ใช่ `NULL` ไม่อย่างนั้นแถวเดิมจะผิดกฎทันที:

```sql error
ALTER TABLE customer ADD COLUMN points INTEGER NOT NULL;
```

คอลัมน์ `UNIQUE` หรือ `PRIMARY KEY` เพิ่มด้วยวิธีนี้ไม่ได้เลย:

```sql error
ALTER TABLE customer ADD COLUMN member_no INTEGER UNIQUE;
```

และค่าเริ่มต้นต้องเป็นค่าคงที่ ไม่ใช่สิ่งที่คำนวณตอนเขียนแถว เช่น เวลาปัจจุบัน:

```sql error
ALTER TABLE customer ADD COLUMN created TEXT DEFAULT CURRENT_TIMESTAMP;
```

> [!TIP]
> ถ้าอยากได้คอลัมน์ `UNIQUE` ให้เพิ่มคอลัมน์ธรรมดาก่อน แล้วสร้าง `UNIQUE INDEX` บนคอลัมน์นั้น (บทที่ 25) ถ้าอยากได้ "เวลาที่สร้างแถว" ให้เพิ่มคอลัมน์โดยไม่มีค่าเริ่มต้น เติมค่าให้แถวเดิมด้วย `UPDATE` แล้วให้โปรแกรมเขียนเวลาเองสำหรับแถวใหม่

## RENAME TO: ตั้งชื่อตารางใหม่

```sql
ALTER TABLE customer RENAME TO client;
SELECT name, city FROM client LIMIT 3;
```

การเปลี่ยนชื่อนี้ละเอียดกว่าที่เห็น ตาราง view index และ trigger อื่นทุกตัวที่เอ่ยชื่อตารางนี้ ถูกเขียนใหม่ให้ใช้ชื่อใหม่ด้วย `orders` เคยชี้ไปที่ `customer` ลองดูว่าตอนนี้มันนิยามไว้อย่างไร (`sqlite_schema` คือตารางที่ฐานข้อมูลเก็บนิยามของทุกอย่างไว้):

```sql
SELECT sql FROM sqlite_schema WHERE name = 'orders';
```

foreign key ของมันตอนนี้เขียนว่า `REFERENCES "client"(id)` แล้ว เปลี่ยนชื่อกลับก่อนไปต่อ:

```sql
ALTER TABLE client RENAME TO customer;
```

## RENAME COLUMN

สมมติร้านอยากให้คำว่า "phone" หมายถึงเบอร์โต๊ะของร้าน และเรียกเบอร์ของลูกค้าว่า `mobile` เพื่อให้เห็นว่า view ก็เปลี่ยนตาม ลองสร้าง view ที่ใช้คอลัมน์นี้ก่อน:

```sql
CREATE VIEW contact AS SELECT name, phone FROM customer;
ALTER TABLE customer RENAME COLUMN phone TO mobile;
SELECT name, mobile FROM customer WHERE city = 'Phuket';
```

view ถูกเขียนใหม่ด้วยชื่อคอลัมน์ใหม่:

```sql
SELECT sql FROM sqlite_schema WHERE name = 'contact';
```

> [!WARN]
> ฐานข้อมูลเขียนใหม่ให้เฉพาะสิ่งที่มันเก็บเอง คือตาราง view index และ trigger แต่ SQL ที่อยู่ใน **โปรแกรมของเรา** ไม่เปลี่ยน โปรแกรมที่ยังเขียนว่า `SELECT phone FROM customer` จะเจอ "no such column" ตั้งแต่วันที่เปลี่ยนชื่อ ค้นชื่อเก่าในโค้ดให้ทั่วก่อนเปลี่ยนชื่อ

## DROP COLUMN

เลิกคิดเรื่องอีเมลแล้ว ลบคอลัมน์ทิ้ง ข้อมูลในคอลัมน์ก็หายไปด้วย:

```sql
ALTER TABLE customer DROP COLUMN email;
SELECT * FROM customer LIMIT 3;
```

คอลัมน์ที่มีสิ่งอื่นพึ่งอยู่ลบไม่ได้ ได้แก่ `PRIMARY KEY` ของตาราง คอลัมน์ `UNIQUE` คอลัมน์ที่มี index คอลัมน์ใน foreign key หรือคอลัมน์ที่ view trigger หรือ `CHECK` ใช้อยู่ ชื่อหมวดสินค้าเป็น `UNIQUE`:

```sql error
ALTER TABLE category DROP COLUMN name;
```

และ view `contact` ยังใช้ `mobile` อยู่:

```sql error
ALTER TABLE customer DROP COLUMN mobile;
```

ถ้าตั้งใจจะลบจริง ให้ลบสิ่งที่พึ่งคอลัมน์นั้นก่อน (view, index) แล้วค่อยลบคอลัมน์

## สิ่งที่ ALTER ทำไม่ได้ กับสูตรที่ปลอดภัย

SQLite ไม่มี `ALTER COLUMN` ถ้าจะเปลี่ยนชนิดของคอลัมน์ เพิ่มหรือเอา `NOT NULL` `CHECK` `UNIQUE` หรือ foreign key ออก เปลี่ยนค่าเริ่มต้น หรือเปลี่ยน primary key ต้องสร้างตารางใหม่:

1. ปิด foreign key (นอก transaction)
2. `BEGIN` transaction ให้ทุกอย่างสำเร็จพร้อมกัน หรือไม่เกิดเลยสักอย่าง
3. สร้างตารางใหม่ตามแบบที่ต้องการ ใช้ชื่อใหม่
4. คัดลอกแถวเข้าไปด้วย `INSERT INTO ... SELECT`
5. ลบตารางเก่า
6. เปลี่ยนชื่อตารางใหม่เป็นชื่อเดิม
7. สร้าง index trigger และ view ที่ตารางเก่าเคยมีขึ้นมาใหม่
8. ตรวจสายโยงด้วย `PRAGMA foreign_key_check` แล้ว `COMMIT` และเปิด foreign key กลับ

ลองให้ `product` มีกฎสองข้อที่ควรมีมาตั้งแต่แรก คือราคาต้องมากกว่า 0 และสต็อกต้องไม่ติดลบ ทำไมต้องปิด foreign key ก่อน เพราะถ้าเปิดอยู่ การลบตาราง `product` คือการลบแถวทั้งหมดของมัน ทั้งที่ `order_item` ยังชี้ไปหาแถวเหล่านั้น:

```sql error
DROP TABLE product;
```

ทำข้อ 1 ก่อน แล้วข้อ 2 ถึง 6 ใน transaction เดียว:

```sql
PRAGMA foreign_keys = OFF;
```

```sql
BEGIN;
CREATE TABLE product_new (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  category_id INTEGER REFERENCES category(id),
  price       REAL NOT NULL CHECK (price > 0),
  stock       INTEGER NOT NULL DEFAULT 0 CHECK (stock >= 0),
  on_sale     INTEGER NOT NULL DEFAULT 1
);
INSERT INTO product_new (id, name, category_id, price, stock, on_sale)
  SELECT id, name, category_id, price, stock, on_sale FROM product;
DROP TABLE product;
ALTER TABLE product_new RENAME TO product;
```

`product` ไม่มี index trigger หรือ view ของตัวเอง ข้อ 7 จึงไม่มีอะไรต้องทำ ข้อ 8 ไม่มีสายขาด จึง commit แล้วเปิดการตรวจกลับ:

```sql
PRAGMA foreign_key_check;
COMMIT;
PRAGMA foreign_keys = ON;
```

สินค้าทั้ง 12 ชิ้นย้ายมาครบ และกฎใหม่ใช้ได้จริง:

```sql
SELECT COUNT(*) FROM product;
```

```sql error
UPDATE product SET stock = stock - 5 WHERE id = 3;
```

น้ำส้ม (`Orange Juice`) เหลือ 0 ชิ้น หักอีก 5 ก็ติดลบ จึงถูกปฏิเสธ

> [!WARN]
> ทำตามลำดับนี้ **สร้างตารางใหม่ก่อน เปลี่ยนชื่อทีหลังสุด** ถ้าเปลี่ยนชื่อตารางเก่าก่อน (`product` เป็น `product_old`) การเปลี่ยนชื่อจะแก้ foreign key ของ `order_item` ให้ชี้ไปที่ `product_old` อย่างตั้งใจ พอลบ `product_old` ทิ้ง รายการในใบสั่งซื้อก็จะชี้ไปหาตารางที่ไม่มีอยู่แล้ว

> [!TIP]
> ก่อนสร้างตารางใหม่แบบนี้ ให้สำรองไฟล์ฐานข้อมูลไว้ก่อน transaction ช่วยไม่ให้การแก้ค้างครึ่งทาง แต่สำเนาไฟล์ช่วยได้แม้ในวันที่เราแก้ผิดเอง

> [!TRY]
> 1. เพิ่มคอลัมน์ `note TEXT` ในตาราง `orders` ใส่ "leave at the door" ให้ใบสั่งซื้อ 15 แล้วแสดงใบสั่งซื้อ 14 และ 15
> 2. เปลี่ยนชื่อคอลัมน์นั้นเป็น `remark` แล้วลบทิ้ง
> 3. สร้างตาราง `category` ใหม่ ให้ชื่อหมวดเป็นข้อความว่างไม่ได้ `CHECK (name <> '')` ใช้สูตรข้างบน แล้วนับจำนวนหมวดตอนท้าย

```sql answer
ALTER TABLE orders ADD COLUMN note TEXT;
UPDATE orders SET note = 'leave at the door' WHERE id = 15;
SELECT * FROM orders WHERE id IN (14, 15);

ALTER TABLE orders RENAME COLUMN note TO remark;
ALTER TABLE orders DROP COLUMN remark;

PRAGMA foreign_keys = OFF;
BEGIN;
CREATE TABLE category_new (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE CHECK (name <> '')
);
INSERT INTO category_new (id, name) SELECT id, name FROM category;
DROP TABLE category;
ALTER TABLE category_new RENAME TO category;
PRAGMA foreign_key_check;
COMMIT;
PRAGMA foreign_keys = ON;
SELECT COUNT(*) FROM category;
```
