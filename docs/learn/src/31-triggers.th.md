# Trigger: คำสั่งที่ทำงานเอง

:: สั่งฐานข้อมูลให้ทำบางอย่างทุกครั้งที่มีการเพิ่ม แก้ หรือลบแถว เช่น จดบันทึก ตัดสต็อก หรือปฏิเสธสิ่งที่ผิดกฎ

## trigger คืออะไร

งานบางอย่างต้องเกิด *ทุกครั้ง* ที่อีกอย่างหนึ่งเกิด ราคาเปลี่ยนเมื่อไร ต้องจดราคาเก่ากับราคาใหม่ไว้ มีรายการสั่งซื้อเพิ่มเมื่อไร ต้องตัดสินค้าออกจากสต็อก ถ้าทุกโปรแกรมที่แก้ข้อมูลต้องจำเรื่องนี้เอง ไม่ช้าก็เร็วจะมีสักโปรแกรมที่ลืม

**trigger** คือชุดคำสั่งที่เก็บไว้ในฐานข้อมูล แล้วทำงานเองเมื่อแถวของตารางถูกเพิ่ม (`INSERT`) แก้ (`UPDATE`) หรือลบ (`DELETE`) ไม่ต้องมีใครจำมารัน ฐานข้อมูลทำให้เอง ไม่ว่าใครเป็นคนแก้ข้อมูล

มาเก็บประวัติการเปลี่ยนราคากัน เริ่มจากตารางสำหรับจด `changed_at` จะใส่เวลาให้เอง (`CURRENT_TIMESTAMP` เป็นเวลา UTC) ตัวอย่างในบทนี้ไม่แสดงคอลัมน์นี้ เพราะรันแต่ละครั้งได้เวลาไม่เหมือนกัน:

```sql
CREATE TABLE price_log (
  id         INTEGER PRIMARY KEY,
  product_id INTEGER NOT NULL,
  old_price  REAL,
  new_price  REAL,
  changed_at TEXT DEFAULT CURRENT_TIMESTAMP
);
```

แล้วสร้าง trigger อ่านได้เกือบเป็นประโยค "สร้าง trigger ชื่อ `product_price_log` ทำงานหลังแถวของ `product` ถูกแก้ แต่ละแถว ให้ทำสิ่งที่อยู่ระหว่าง `BEGIN` กับ `END`":

```sql
CREATE TRIGGER product_price_log
AFTER UPDATE ON product
BEGIN
  INSERT INTO price_log (product_id, old_price, new_price)
  VALUES (OLD.id, OLD.price, NEW.price);
END;
```

เปลี่ยนราคากาแฟ แล้วดูตารางประวัติ เราไม่ได้เขียนลง `price_log` เองเลย:

```sql
UPDATE product SET price = 60 WHERE id = 1;
SELECT id, product_id, old_price, new_price FROM price_log;
```

trigger จดไว้ให้แล้ว สินค้า 1 เปลี่ยนจาก 55 เป็น 60

## NEW และ OLD

ใน trigger `NEW` คือแถวหลังการเปลี่ยน `OLD` คือแถวก่อนการเปลี่ยน `NEW.price` คือราคาใหม่ `OLD.price` คือราคาเก่า มีตัวไหนให้ใช้บ้างขึ้นกับชนิดของ trigger:

| trigger ของ | `OLD` | `NEW` |
|---|---|---|
| `INSERT` | ไม่มี (ก่อนหน้านี้ไม่มีแถวนี้) | แถวที่เพิ่มเข้ามา |
| `UPDATE` | แถวก่อนแก้ | แถวหลังแก้ |
| `DELETE` | แถวที่ถูกลบ | ไม่มี (แถวหายไปแล้ว) |

trigger ทำงาน **ครั้งละแถว** ทุกแถวที่คำสั่งไปแตะ ลองดูว่าประวัติของเราเป็นอย่างไร เมื่อคำสั่งหนึ่งแก้ 3 แถว และไม่ได้แก้ราคาด้วยซ้ำ:

```sql
UPDATE product SET stock = stock + 10 WHERE category_id = 4;
SELECT id, product_id, old_price, new_price FROM price_log;
```

มีแถวใหม่ในประวัติ 3 แถว เครื่องเขียนชิ้นละแถว แต่ราคาเก่ากับราคาใหม่เท่ากันหมด trigger ทำงานกับ *ทุก* การแก้ `product` แม้จะแก้แค่ `stock` ประวัติจึงเต็มไปด้วยแถวที่ไม่มีความหมาย

## UPDATE OF และ WHEN: ทำงานเฉพาะเมื่อจำเป็น

มีสองอย่างที่ช่วยให้ trigger ทำงานน้อยลง:

- `UPDATE OF คอลัมน์` ทำงานเฉพาะเมื่อ `UPDATE` นั้นแก้คอลัมน์นี้
- `WHEN เงื่อนไข` ทำงานเฉพาะแถวที่เงื่อนไขเป็นจริง

trigger แก้ไขไม่ได้ เราจึงลบทิ้ง (`DROP TRIGGER`) ล้างประวัติ แล้วสร้างใหม่ให้ดีกว่าเดิม:

```sql
DROP TRIGGER product_price_log;
DELETE FROM price_log;

CREATE TRIGGER product_price_log
AFTER UPDATE OF price ON product
WHEN OLD.price <> NEW.price
BEGIN
  INSERT INTO price_log (product_id, old_price, new_price)
  VALUES (OLD.id, OLD.price, NEW.price);
END;
```

ลองแก้สามครั้ง ครั้งแรกแก้แค่ stock ครั้งที่สองตั้งราคากาแฟเป็น 60 ซึ่งเท่าเดิม ครั้งที่สามขึ้นราคาเบเกอรี่ 10%:

```sql
UPDATE product SET stock = stock - 10 WHERE category_id = 4;
UPDATE product SET price = 60 WHERE id = 1;
UPDATE product SET price = price * 1.1 WHERE category_id = 2;
SELECT id, product_id, old_price, new_price FROM price_log;
```

ประวัติมีแค่เบเกอรี่ 3 ชิ้น Croissant 35 เป็น 38.5, Banana Bread 60 เป็น 66, Cheesecake 120 เป็น 132 การแก้ stock ไม่ได้แตะ `price` จึงไม่ผ่าน `UPDATE OF price` ส่วนราคากาแฟไม่ได้เปลี่ยนจริง จึงไม่ผ่าน `WHEN`

## ตัดสต็อกให้ถูกเสมอ: AFTER INSERT

เมื่อมีรายการสั่งซื้อเข้ามาใน `order_item` สินค้าจำนวนนั้นก็ออกจากชั้น ให้ trigger ทำทุกครั้ง:

```sql
CREATE TRIGGER order_item_take_stock
AFTER INSERT ON order_item
BEGIN
  UPDATE product SET stock = stock - NEW.qty WHERE id = NEW.product_id;
END;
```

`NEW.qty` กับ `NEW.product_id` มาจากรายการที่เพิ่งเพิ่มเข้ามา ดูสต็อกของ Cheesecake กับ Pen ก่อน:

```sql
SELECT id, name, stock FROM product WHERE id IN (6, 11);
```

ลูกค้าคนที่ 10 สั่งชีสเค้ก 2 ชิ้น ปากกา 5 ด้าม:

```sql
INSERT INTO orders (id, customer_id, ordered, status) VALUES (16, 10, '2026-12-01', 'paid');
INSERT INTO order_item (order_id, product_id, qty, price) VALUES (16, 6, 2, 120), (16, 11, 5, 15);
SELECT id, name, stock FROM product WHERE id IN (6, 11);
```

Cheesecake ลดจาก 8 เหลือ 6 Pen ลดจาก 300 เหลือ 295 trigger ทำงานสองครั้ง รายการละครั้ง

## ปฏิเสธสิ่งที่ผิดกฎ: RAISE(ABORT)

trigger แบบ `BEFORE` ทำงาน *ก่อน* แถวจะเข้าไป จึงหยุดมันได้ `RAISE(ABORT, 'ข้อความ')` หยุดคำสั่งพร้อมข้อความ error ที่เราเขียน และย้อนทุกอย่างที่คำสั่งนั้นทำไปแล้ว กฎของเราคือ รายการสั่งซื้อห้ามสั่งเกินของที่มีในสต็อก:

```sql
CREATE TRIGGER order_item_check_stock
BEFORE INSERT ON order_item
WHEN (SELECT stock FROM product WHERE id = NEW.product_id) < NEW.qty
BEGIN
  SELECT RAISE(ABORT, 'not enough stock');
END;
```

`RAISE` เขียนไว้ใน `SELECT` นี่เป็นวิธีเรียกมันตามปกติ ทีนี้เพิ่มอีกสองรายการในใบที่ 16 สมุด 1 เล่มซึ่งไม่มีปัญหา กับชีสเค้ก 20 ชิ้นซึ่งเหลือแค่ 6:

```sql error
INSERT INTO order_item (order_id, product_id, qty, price) VALUES (16, 10, 1, 30), (16, 6, 20, 120);
```

ได้ข้อความ error ที่เราเขียนไว้ แล้วรายการสมุดที่ผ่านไปแล้ว กับสต็อกที่ trigger ของมันตัดไปล่ะ ดูกัน:

```sql
SELECT id, name, stock FROM product WHERE id IN (6, 10);
SELECT * FROM order_item WHERE order_id = 16;
```

สต็อกของ Notebook ยังเป็น 75 และใบที่ 16 ยังมี 2 รายการเท่าเดิม `ABORT` ย้อนทั้งคำสั่ง รวมทั้งแถวแรกและสิ่งที่ trigger ของมันทำ คำสั่งหนึ่งจะสำเร็จทั้งหมด หรือไม่เกิดอะไรเลย

> [!TIP]
> ก่อนเขียน trigger เพื่อบังคับกฎ ลองดูก่อนว่า constraint ธรรมดาทำได้ไหม (บทที่ 21) `CHECK (price > 0)` สั้นกว่า อ่านง่ายกว่า และไม่มีวันลืม trigger มีไว้สำหรับกฎที่ constraint เขียนไม่ได้ เช่นกฎนี้ ที่ต้องไปดูอีกตารางหนึ่ง

## INSTEAD OF: ทำให้ view แก้ข้อมูลได้

บทที่ 30 เราเห็นแล้วว่าแก้ข้อมูลผ่าน view ตรงๆ ไม่ได้ trigger แบบ `INSTEAD OF` บอกฐานข้อมูลว่าให้ทำอะไร *แทน* คือเมื่อมีคนแก้ view ให้รันคำสั่งเหล่านี้กับตารางจริง สร้าง `customer_public` อีกครั้ง (view ที่ไม่มีเบอร์โทร) พร้อม trigger สำหรับ `UPDATE` และ `INSERT`:

```sql
CREATE VIEW customer_public AS
SELECT id, name, city FROM customer;

CREATE TRIGGER customer_public_update
INSTEAD OF UPDATE ON customer_public
BEGIN
  UPDATE customer SET name = NEW.name, city = NEW.city WHERE id = OLD.id;
END;

CREATE TRIGGER customer_public_insert
INSTEAD OF INSERT ON customer_public
BEGIN
  INSERT INTO customer (id, name, city, joined) VALUES (NEW.id, NEW.name, NEW.city, '2026-12-01');
END;
```

ตอนนี้ view รับ `UPDATE` และ `INSERT` ได้แล้ว `RETURNING` (บทที่ 18) แสดงแถวที่ผ่าน view เข้าไป:

```sql
UPDATE customer_public SET city = 'Phuket' WHERE id = 3 RETURNING id, name, city;
INSERT INTO customer_public (id, name, city) VALUES (11, 'Dao Rungroj', 'Trang') RETURNING id, name, city;
SELECT * FROM customer WHERE id IN (3, 11);
```

ตาราง `customer` ตัวจริงเปลี่ยนแล้ว Anan Wongsa ย้ายไปอยู่ภูเก็ต และ Dao Rungroj เป็นลูกค้าใหม่ โดย trigger ใส่ `joined` ให้ คนที่ใช้ view ไม่มีวันเห็นเบอร์โทร แต่ยังแก้ชื่อและเมืองได้

## ดู ลบ และเมื่อไรไม่ควรใช้ trigger

trigger เก็บอยู่ใน `sqlite_schema` เหมือนกัน โดยมี `type` เป็น `trigger` ส่วน `tbl_name` คือตารางหรือ view ที่มันผูกอยู่:

```sql
SELECT name, tbl_name FROM sqlite_schema WHERE type = 'trigger' ORDER BY name;
```

`DROP TRIGGER` ลบ trigger (`IF EXISTS` ไม่บ่นถ้าไม่มี) และเมื่อลบตาราง trigger ของตารางนั้นก็ถูกลบไปด้วย

```sql
DROP TRIGGER customer_public_insert;
DROP TRIGGER IF EXISTS no_such_trigger;
SELECT name FROM sqlite_schema WHERE type = 'trigger' ORDER BY name;
```

> [!WARN]
> trigger ทำงานลับหลัง นี่ทั้งเป็นจุดแข็งและจุดอันตราย คนที่สั่ง `INSERT INTO order_item` แล้วเห็นสต็อกเปลี่ยนจะงงว่าเกิดอะไรขึ้น และ trigger ที่เรียก trigger อื่นต่อกันหลายทอดก็ตามยาก และทำให้การเขียนทุกครั้งช้าลง ใช้ trigger กับสิ่งที่ *ต้อง* เกิดเสมอไม่ว่าใครเขียนข้อมูล เช่น บันทึกประวัติ รักษาตัวเลขให้ตรงกัน กฎที่ constraint เขียนไม่ได้ อย่าใช้กับขั้นตอนทางธุรกิจที่ควรอยู่ในโปรแกรม เช่น ส่งอีเมลเมื่อลูกค้าจ่ายเงิน และจดไว้ให้ชัดว่าฐานข้อมูลมี trigger อะไรบ้าง

> [!TRY]
> 1. สร้าง trigger `order_item_give_back` ที่คืนสต็อกเมื่อรายการสั่งซื้อถูกลบ (ใช้ `OLD`) แล้วลบรายการชีสเค้กของใบที่ 16 ดูสต็อกของ Cheesecake
> 2. สร้าง trigger แบบ `BEFORE UPDATE OF price` บน `product` ที่ปฏิเสธราคา 0 หรือต่ำกว่า ด้วยข้อความ `a price must be more than 0` แล้วตั้งราคา Green Tea (id 2) เป็น 50 ซึ่งต้องผ่าน

```sql answer
CREATE TRIGGER order_item_give_back
AFTER DELETE ON order_item
BEGIN
  UPDATE product SET stock = stock + OLD.qty WHERE id = OLD.product_id;
END;
DELETE FROM order_item WHERE order_id = 16 AND product_id = 6;
SELECT id, name, stock FROM product WHERE id = 6;

CREATE TRIGGER product_price_positive
BEFORE UPDATE OF price ON product
WHEN NEW.price <= 0
BEGIN
  SELECT RAISE(ABORT, 'a price must be more than 0');
END;
UPDATE product SET price = 50 WHERE id = 2;
SELECT id, name, price FROM product WHERE id = 2;
```
