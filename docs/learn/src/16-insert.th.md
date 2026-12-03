# INSERT: เพิ่มข้อมูลลงตาราง

:: ร้านมีลูกค้าใหม่ สินค้าใหม่ ใบสั่งซื้อใหม่ทุกวัน บทนี้คือวิธีเพิ่มแถวใหม่ลงตาราง

## เพิ่มหนึ่งแถวด้วย INSERT ... VALUES

ที่ผ่านมาเราอ่านข้อมูลอย่างเดียว ตั้งแต่บทนี้เราจะ **เปลี่ยน** ข้อมูล คำสั่งแรกคือ `INSERT` ใช้เพิ่มแถวใหม่ เขียนชื่อตาราง ตามด้วยรายชื่อคอลัมน์ในวงเล็บ แล้ว `VALUES` กับค่าของแต่ละคอลัมน์ตามลำดับเดียวกัน:

```sql
INSERT INTO customer (id, name, city, phone, joined)
VALUES (11, 'Preecha Somboon', 'Bangkok', '081-000-1111', '2026-11-30');
```

ฐานข้อมูลตอบว่าเปลี่ยน 1 แถว คือเพิ่มลูกค้าหนึ่งคน ลองอ่านดูว่าเข้าไปจริง:

```sql
SELECT * FROM customer WHERE id = 11;
```

ค่าที่เป็นข้อความต้องอยู่ในเครื่องหมาย `'...'` ส่วนตัวเลขเขียนเฉยๆ ได้

> [!TIP]
> ถ้าข้อความมีเครื่องหมาย `'` อยู่ข้างใน ให้เขียนซ้ำสองตัว เช่น `'Chef''s Choice'` จะได้ข้อความ `Chef's Choice`

## ทำไมต้องเขียนรายชื่อคอลัมน์

ถ้าไม่เขียนรายชื่อคอลัมน์ ต้องให้ค่าครบทุกคอลัมน์ ตามลำดับที่ตารางเก็บไว้พอดี:

```sql
INSERT INTO category VALUES (5, 'Frozen');
```

แบบนี้ใช้ได้ แต่ถ้าให้ค่าไม่ครบ ฐานข้อมูลจะไม่ยอม:

```sql error
INSERT INTO category VALUES ('Ice Cream');
```

> [!WARN]
> เขียนรายชื่อคอลัมน์ทุกครั้ง แม้จะให้ค่าครบทุกคอลัมน์ก็ตาม คำสั่งที่ไม่มีรายชื่อคอลัมน์ผูกอยู่กับลำดับคอลัมน์ของตาราง ถ้าวันหนึ่งตารางมีคอลัมน์เพิ่ม คำสั่งนั้นจะพังทันที และถ้าสลับลำดับค่าโดยไม่ตั้งใจ (เช่น ราคากับจำนวน) ฐานข้อมูลก็เก็บผิดคอลัมน์ให้เงียบๆ โดยไม่มีใครรู้

## หลายแถวในคำสั่งเดียว

ใส่หลายวงเล็บหลัง `VALUES` คั่นด้วยจุลภาค ก็ได้หลายแถวในคำสั่งเดียว:

```sql
INSERT INTO product (name, category_id, price, stock) VALUES
  ('Iced Cocoa', 1, 50, 40),
  ('Sandwich',   2, 65, 15),
  ('Eraser',     4, 10, 100);
```

```sql
SELECT * FROM product WHERE id > 12;
```

สังเกตว่าเราไม่ได้ให้ `id` เลย แต่สินค้าใหม่ได้เลข 13, 14 และ 15 ต่อจากสินค้าเดิม หัวข้อถัดไปจะเล่าว่าเลขนี้มาจากไหน

## คอลัมน์ที่ไม่ได้ให้ค่า: DEFAULT และ NULL

คอลัมน์ที่ไม่อยู่ในรายชื่อ จะได้ **ค่าเริ่มต้น** (default) ของคอลัมน์นั้น ตาราง `product` กำหนดไว้ว่า `stock` มีค่าเริ่มต้นเป็น `0` ถ้าเพิ่มสินค้าโดยไม่บอกจำนวน ก็ได้ 0:

```sql
INSERT INTO product (name, category_id, price) VALUES ('Ice Cream', 5, 35);
SELECT id, name, price, stock FROM product WHERE name = 'Ice Cream';
```

คอลัมน์ที่ไม่มีค่าเริ่มต้น จะได้ `NULL` เช่นลูกค้าที่ยังไม่รู้เมืองและเบอร์โทร:

```sql
INSERT INTO customer (name, joined) VALUES ('Chanida Rakdee', '2026-12-01');
SELECT * FROM customer WHERE name = 'Chanida Rakdee';
```

ถ้าอยากได้ค่าเริ่มต้น ให้ละคอลัมน์นั้นไว้จากรายชื่อ (SQLite ไม่รับคำว่า `DEFAULT` เป็นค่าในวงเล็บ `VALUES`) ส่วนการตั้งค่าเริ่มต้นให้คอลัมน์ อยู่ในบทที่ 21

## เลข id ที่ฐานข้อมูลให้เอง

ทุกตารางของร้านมี `id INTEGER PRIMARY KEY` คอลัมน์แบบนี้พิเศษ ถ้าไม่ให้ค่า ฐานข้อมูลจะให้เลขเอง คือ **เลขที่มากที่สุดในตารางบวกหนึ่ง** ลูกค้าคนเมื่อกี้จึงได้ `id` เป็น 12

พอเพิ่มแถวแล้ว มักอยากรู้ว่าได้เลขอะไร เพื่อเอาไปใช้ต่อ ฟังก์ชัน `last_insert_rowid()` บอกเลขของแถวล่าสุดที่เพิ่ม:

```sql
SELECT last_insert_rowid();
```

ตัวอย่างจริงคือการเปิดใบสั่งซื้อใหม่ เพิ่มใบสั่งซื้อก่อน แล้วดูว่าได้เลขอะไร:

```sql
INSERT INTO orders (customer_id, ordered, status) VALUES (1, '2026-12-01', 'paid');
SELECT last_insert_rowid();
```

ใบสั่งซื้อใหม่คือเลข 16 เราจะใช้เลขนี้เพิ่มรายการสินค้าในหัวข้อถัดไป

> [!NOTE]
> `last_insert_rowid()` จำแค่แถวล่าสุดที่การเชื่อมต่อ (connection) ของเราเพิ่มเอง คนอื่นเพิ่มแถวพร้อมกันก็ไม่ปนกัน ในโปรแกรม Rust ของ Phai SQL มีวิธีอ่านค่านี้ได้โดยตรงเช่นกัน

## INSERT ... SELECT: เพิ่มจากผลของคำสั่ง SELECT

แทนที่จะพิมพ์ค่าเอง ให้ `SELECT` หาค่ามาให้ก็ได้ ลูกค้าคนที่ 1 อยากสั่งของเหมือนใบสั่งซื้อที่ 1 ทุกอย่าง เราคัดลอกรายการของใบที่ 1 มาใส่ใบที่ 16:

```sql
INSERT INTO order_item (order_id, product_id, qty, price)
SELECT 16, product_id, qty, price
FROM order_item
WHERE order_id = 1;
```

`SELECT` ได้ 2 แถว จึงเพิ่ม 2 แถว คอลัมน์ของ `SELECT` เข้าคู่กับรายชื่อคอลัมน์ตามลำดับ (`16` ไปที่ `order_id` และต่อๆ ไป):

```sql
SELECT * FROM order_item WHERE order_id = 16;
```

ราคาที่คัดลอกมาเป็นราคาตอนขายครั้งก่อน ถ้าอยากได้ราคาปัจจุบันของสินค้า ก็ `JOIN` กับ `product` แล้วเลือก `product.price` แทน `SELECT` ข้างใน `INSERT` เขียนได้ทุกอย่างที่เรียนมา ทั้ง `WHERE`, `JOIN` และ `GROUP BY`

## เมื่อฐานข้อมูลไม่ยอมรับแถว

ตารางมีกฎ (constraint) คอยกันข้อมูลผิด ถ้าแถวใหม่ผิดกฎ ฐานข้อมูลจะไม่เพิ่มแถวนั้น และบอกว่าผิดกฎข้อไหน กฎที่มือใหม่เจอบ่อยมีสี่แบบ

**NOT NULL**: คอลัมน์นี้ต้องมีค่า สินค้าต้องมีราคา:

```sql error
INSERT INTO product (name, category_id) VALUES ('Mystery Box', 3);
```

**UNIQUE**: ห้ามซ้ำกับแถวอื่น ชื่อหมวดสินค้าซ้ำกันไม่ได้:

```sql error
INSERT INTO category (name) VALUES ('Drinks');
```

**PRIMARY KEY**: `id` ซ้ำไม่ได้ เพราะเป็นตัวระบุแถว ลูกค้าเลข 1 มีอยู่แล้ว:

```sql error
INSERT INTO customer (id, name) VALUES (1, 'Somsak Dee');
```

ข้อความบอกว่า `UNIQUE` เพราะคีย์หลัก (primary key) ก็คือค่าที่ห้ามซ้ำแบบหนึ่ง

**FOREIGN KEY**: ค่าที่อ้างถึงตารางอื่นต้องมีอยู่จริง ไม่มีหมวดสินค้าเลข 99:

```sql error
INSERT INTO product (name, category_id, price) VALUES ('Mystery Box', 99, 100);
```

คำสั่งที่ผิดกฎจะไม่เปลี่ยนอะไรเลยทั้งคำสั่ง แม้เพิ่มหลายแถวแล้วผิดแค่แถวเดียว ในตัวอย่างนี้ `'Toys'` ถูกต้อง แต่ `'Drinks'` ซ้ำ:

```sql error
INSERT INTO category (name) VALUES ('Toys'), ('Drinks');
```

```sql
SELECT * FROM category;
```

ไม่มี `Toys` ในตาราง ทั้งคำสั่งถูกยกเลิก ไม่ใช่ครึ่งๆ กลางๆ กฎแต่ละแบบมีบทของมันเอง (บทที่ 21 และ 22)

> [!TRY]
> 1. เพิ่มหมวดสินค้าชื่อ `'Fruit'` แล้วดูว่าได้ `id` เลขอะไร
> 2. เพิ่มสินค้า `'Mango'` ในหมวดนั้น ราคา 30 บาท มี 50 ชิ้น
> 3. ลูกค้าเลข 7 สั่งของเหมือนใบสั่งซื้อที่ 15 อีกครั้ง วันที่ `'2026-12-02'` สถานะ `'paid'` เพิ่มใบสั่งซื้อใหม่และรายการของมัน

```sql answer
INSERT INTO category (name) VALUES ('Fruit');
SELECT last_insert_rowid();
INSERT INTO product (name, category_id, price, stock) VALUES ('Mango', 6, 30, 50);
INSERT INTO orders (customer_id, ordered, status) VALUES (7, '2026-12-02', 'paid');
SELECT last_insert_rowid();
INSERT INTO order_item (order_id, product_id, qty, price)
SELECT 17, product_id, qty, price FROM order_item WHERE order_id = 15;
SELECT * FROM order_item WHERE order_id = 17;
```
