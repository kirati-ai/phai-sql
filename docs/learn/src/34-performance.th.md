# ทำให้คิวรีเร็ว

:: ฐานข้อมูลหาแถวที่เราขออย่างไร index ช่วยตรงไหน และนิสัยเล็กๆ ที่ทำให้คิวรีเร็วแม้ข้อมูลจะมีเป็นล้านแถว

## ฐานข้อมูลหาแถวอย่างไร

ร้านฝึกหัดของเรามีลูกค้าแค่ 10 คน คำสั่งไหนก็เร็ว แต่ร้านจริงอาจมีลูกค้าเป็นแสนคน ใบสั่งซื้อเป็นล้านใบ ตอนนั้นคำสั่งที่เขียนต่างกันนิดเดียวอาจเร็วต่างกันเป็นพันเท่า บทนี้จะเล่าว่าทำไม

เวลาเราถามว่า "ลูกค้าที่อยู่ภูเก็ตมีใครบ้าง" ฐานข้อมูลมีทางหาได้สองแบบ:

- **อ่านทุกแถว** (scan) เปิดดูลูกค้าทีละคนตั้งแต่คนแรกถึงคนสุดท้าย ดูว่าเมืองตรงไหม เหมือนหาคำในหนังสือโดยอ่านทุกหน้า ลูกค้าแสนคนก็ต้องดูแสนแถว
- **หาผ่าน index** (search) ถ้ามี index ของคอลัมน์ `city` ฐานข้อมูลกระโดดไปที่ "Phuket" ได้ทันที เหมือนเปิดดัชนีท้ายเล่มแล้วไปหน้านั้นเลย ดูแค่ไม่กี่แถวที่ตรง

```sql
SELECT id, name FROM customer WHERE city = 'Phuket';
```

ผลเหมือนกันทั้งสองทาง คือลูกค้า 2 คน ต่างกันแค่ความเร็ว SQL ไม่ให้เราเลือกเองว่าจะหาแบบไหน ฐานข้อมูลดูว่ามี index อะไรให้ใช้ แล้ววาง **แผนการรัน** (query plan) เอง หน้าที่ของเราคือเตรียม index ที่ใช่ และเขียนคำสั่งให้ index ช่วยได้

การหาด้วย `id` ของตารางเร็วเสมอ เพราะ `INTEGER PRIMARY KEY` คือลำดับที่ตารางเก็บแถวอยู่แล้ว ไม่ต้องสร้าง index เพิ่ม:

```sql
SELECT name, price FROM product WHERE id = 5;
```

## ดูแผนการรัน

ใน SQLite คำสั่ง `EXPLAIN QUERY PLAN` บอกแผนการรันของคิวรี phai-sql ยังไม่มีคำสั่งนี้ (เป็น error) ตัวอย่างนี้จึงแสดงไว้เฉยๆ ไม่ได้รัน:

```sql norun
EXPLAIN QUERY PLAN SELECT id, name FROM customer WHERE city = 'Phuket';
```

ตอนยังไม่มี index แผนจะบอกว่าต้องอ่านทุกแถวของตาราง `customer`:

```text
SCAN customer
```

ใน **Phai Database Studio** ดูแผนของไฟล์ phai-sql ได้: พิมพ์คิวรีในแท็บ SQL แล้วกดปุ่ม *แผนการรัน* (หรือ *ตาราง > แสดงแผนการรัน*, <kbd>Ctrl</kbd>+<kbd>L</kbd>) โปรแกรมจะแสดงแผนโดยไม่รันคิวรี ใช้คำเดียวกับ SQLite:

| คำในแผน | แปลว่า |
|---|---|
| `SCAN customer` | อ่านทุกแถวของตาราง |
| `SEARCH customer USING INDEX customer_city (city=?)` | หาผ่าน index ชื่อ `customer_city` |
| `SEARCH product USING INTEGER PRIMARY KEY (rowid=?)` | หาด้วย `id` ตรงๆ |
| `USING COVERING INDEX` | ทุกคอลัมน์ที่ขออยู่ใน index แล้ว ไม่ต้องเปิดตารางเลย |
| `USE TEMP B-TREE FOR ORDER BY` | ต้องเรียงผลเองหลังอ่าน (ไม่มี index ที่เรียงไว้ให้) |

แผนที่แสดงในบทนี้เป็นแผนที่ SQLite วาง phai-sql วางแผนของตัวเอง ส่วนใหญ่ได้แบบเดียวกัน แต่บางคิวรีอาจเลือกต่างไปบ้าง อยากรู้แผนจริงของไฟล์ไหน ใช้ *แสดงแผนการรัน* ดูได้เลย

## index สำหรับ WHERE, JOIN และ ORDER BY

[บทที่ 25](25-indexes.html) สอนวิธีสร้าง index แล้ว ตรงนี้มาดูว่าควรสร้างที่คอลัมน์ไหน กฎง่ายๆ คือ **สร้าง index ให้คอลัมน์ที่ใช้หาบ่อย** ซึ่งมักอยู่สามที่:

1. คอลัมน์ใน `WHERE` ที่ใช้กรองบ่อย เช่น `city`
2. คอลัมน์ที่ใช้ `JOIN` โยงไปหาตารางอื่น โดยเฉพาะ foreign key เช่น `orders.customer_id` และ `order_item.product_id`
3. คอลัมน์ใน `ORDER BY` ที่เรียงบ่อย เช่น `orders.ordered` (วันที่สั่ง)

```sql
CREATE INDEX customer_city ON customer(city);
CREATE INDEX orders_customer ON orders(customer_id);
CREATE INDEX order_item_product ON order_item(product_id);
CREATE INDEX orders_ordered ON orders(ordered);
```

ทีนี้คิวรีเรื่องภูเก็ตเมื่อกี้ไม่ต้องอ่านทุกแถวแล้ว แผนเปลี่ยนเป็น:

```text
SEARCH customer USING INDEX customer_city (city=?)
```

ส่วน JOIN ฐานข้อมูลมักอ่านตารางหนึ่ง แล้วเอาแต่ละแถวไปหาคู่ในอีกตาราง ถ้าฝั่งที่ถูกหามี index การหาคู่แต่ละครั้งก็เร็ว เช่น "สินค้า Coffee ถูกสั่งไปในใบไหนบ้าง":

```sql
SELECT p.name, oi.order_id, oi.qty
FROM product AS p
JOIN order_item AS oi ON oi.product_id = p.id
WHERE p.id = 1
ORDER BY oi.order_id;
```

กาแฟอยู่ใน 5 ใบสั่งซื้อ แผนของคิวรีนี้คือหา `product` ด้วย `id` แล้วหาแถวใน `order_item` ผ่าน index ใหม่:

```text
SEARCH p USING INTEGER PRIMARY KEY (rowid=?)
SEARCH oi USING INDEX order_item_product (product_id=?)
USE TEMP B-TREE FOR ORDER BY
```

บรรทัดสุดท้ายบอกว่าแถวที่หาได้ถูกเรียงตาม `order_id` อีกที ซึ่งไม่เป็นไร เพราะเรียงแค่ไม่กี่แถวที่เจอ

ถ้าไม่มี `order_item_product` บรรทัดที่สองจะเป็น `SCAN oi` คือต้องอ่านรายการสินค้าทุกแถวของทุกใบสั่งซื้อ

index ยังช่วย `ORDER BY` ได้ด้วย เพราะ index เก็บค่าเรียงไว้แล้ว ฐานข้อมูลอ่านตามลำดับของ index ได้เลย ไม่ต้องเรียงใหม่ เช่น ใบสั่งซื้อ 3 ใบล่าสุด:

```sql
SELECT id, ordered, status FROM orders ORDER BY ordered DESC LIMIT 3;
```

```text
SCAN orders USING INDEX orders_ordered
```

> [!WARN]
> อย่าสร้าง index ให้ทุกคอลัมน์ index ทุกตัวต้องถูกแก้ทุกครั้งที่เพิ่ม แก้ หรือลบแถว จึงทำให้การเขียนช้าลงและไฟล์ใหญ่ขึ้น สร้างเฉพาะคอลัมน์ที่ใช้หาจริง และตารางเล็กๆ ไม่กี่ร้อยแถวไม่ต้องมี index ก็เร็วอยู่แล้ว

## เขียน WHERE ให้ index ช่วยได้

index เรียงค่าของ **คอลัมน์ตามที่เก็บไว้** ถ้าเราเอาคอลัมน์ไปผ่านฟังก์ชันหรือคำนวณก่อนเทียบ ฐานข้อมูลใช้ index ไม่ได้ เพราะค่าที่ได้ไม่ใช่ค่าที่ index เรียงไว้ ต้องคำนวณทุกแถวแล้วเทียบทีละแถว

ตัวอย่าง: ใบสั่งซื้อของเดือนตุลาคม 2026 เขียนได้สองแบบ ได้ผลเท่ากัน (6 ใบ):

```sql
-- แบบนี้ต้องอ่านทุกแถว: substr() กับคอลัมน์ ทำให้ใช้ index ไม่ได้
SELECT id, ordered FROM orders
WHERE substr(ordered, 1, 7) = '2026-10'
ORDER BY id;
```

```sql
-- แบบนี้ใช้ index orders_ordered ได้: เทียบคอลัมน์ตรงๆ เป็นช่วง
SELECT id, ordered FROM orders
WHERE ordered >= '2026-10-01' AND ordered < '2026-11-01'
ORDER BY id;
```

แผนของแบบแรกคือ `SCAN orders` ส่วนแบบที่สองคือ `SEARCH orders USING COVERING INDEX orders_ordered (ordered>? AND ordered<?)` (covering เพราะ `id` กับ `ordered` อยู่ใน index ครบ) วิธีจำ: **ปล่อยคอลัมน์ให้อยู่ตัวเดียว ฝั่งหนึ่งของเครื่องหมาย** แล้วไปคำนวณที่ค่าอีกฝั่งแทน

เรื่องเดียวกันเกิดกับ `LIKE`:

- `LIKE 'Ph%'` (ขึ้นต้นด้วย) ค่าที่ขึ้นต้นเหมือนกันอยู่ติดกันใน index ฐานข้อมูลจึง *มีโอกาส* ใช้ index ได้
- `LIKE '%et'` (ลงท้ายด้วย) หรือ `LIKE '%uk%'` (มีอยู่ข้างใน) ใช้ index ไม่ได้เลย ต้องอ่านทุกแถวเสมอ เหมือนหาคำที่ลงท้ายด้วย "et" ในพจนานุกรม ต้องไล่อ่านทั้งเล่ม

```sql
SELECT name, city FROM customer WHERE city LIKE 'Ph%';
```

```sql
SELECT name, city FROM customer WHERE city LIKE '%et';
```

สองคำสั่งนี้ได้ลูกค้าภูเก็ต 2 คนเหมือนกัน แต่ถ้าข้อมูลเยอะ แบบขึ้นต้นด้วยเท่านั้นที่มีทางเร็ว

> [!NOTE]
> `LIKE` ไม่สนตัวพิมพ์เล็กใหญ่ของภาษาอังกฤษ SQLite จึงใช้ index ช่วย `LIKE 'Ph%'` เฉพาะเมื่อ index นั้นสร้างด้วย `COLLATE NOCASE` ส่วน phai-sql ตอนนี้ยังอ่านทุกแถวเมื่อเจอ `LIKE` ถ้าอยากให้การค้นแบบขึ้นต้นด้วยเร็วบนทั้งสองตัว เขียนเป็นช่วงแทน: `city >= 'Ph' AND city < 'Pi'` ซึ่งใช้ index ธรรมดาได้ (แต่ต่างจาก `LIKE` ตรงที่แยกตัวพิมพ์เล็กใหญ่)

```sql
SELECT name, city FROM customer WHERE city >= 'Ph' AND city < 'Pi';
```

## ขอเท่าที่ใช้

ยิ่งฐานข้อมูลต้องอ่าน คัดลอก และส่งข้อมูลน้อย คำตอบก็ยิ่งมาเร็ว นิสัยสามข้อที่ช่วยได้มาก:

**เลือกเฉพาะคอลัมน์ที่ใช้** แทน `SELECT *` ข้อมูลที่ส่งกลับมาก็น้อยลง และบางครั้งทุกคอลัมน์ที่ขออยู่ใน index แล้ว ฐานข้อมูลไม่ต้องเปิดตารางเลย (แผนจะบอก `COVERING INDEX`) เช่น คิวรีนี้ขอแค่ `city` ซึ่งอยู่ใน `customer_city` ครบ:

```sql
SELECT DISTINCT city FROM customer ORDER BY city;
```

**ใส่ `LIMIT` เมื่อต้องการแค่ไม่กี่แถว** เช่น หน้าแรกของรายการ หรือ "5 อันดับแรก" ถ้ามี index ที่เรียงตาม `ORDER BY` อยู่แล้ว ฐานข้อมูลอ่านแค่ไม่กี่แถวแรกแล้วหยุดได้เลย (แบบใบสั่งซื้อล่าสุด 3 ใบข้างบน)

**ถามว่า "มีไหม" ด้วย `EXISTS` ไม่ใช่นับ** ถ้าอยากรู้แค่ว่าลูกค้าคนที่ 1 เคยสั่งซื้อไหม `count(*)` ต้องนับให้ครบทุกใบ แต่ `EXISTS` หยุดทันทีที่เจอใบแรก:

```sql
-- นับทุกใบ แล้วค่อยดูว่ามากกว่า 0 ไหม
SELECT (SELECT count(*) FROM orders WHERE customer_id = 1) > 0 AS has_orders;
```

```sql
-- เจอใบแรกก็ตอบได้เลย
SELECT EXISTS (SELECT 1 FROM orders WHERE customer_id = 1) AS has_orders;
```

ทั้งสองตอบ `1` (มี) ลูกค้าคนที่ 1 มี 3 ใบ ต่างกันไม่มาก แต่ถ้าเป็นลูกค้าที่มีหมื่นใบ `EXISTS` ดูแค่ใบเดียว ใช้แบบเดียวกันใน `WHERE` ได้ เช่น ลูกค้าที่เคยสั่งซื้อ:

```sql
SELECT name FROM customer AS c
WHERE EXISTS (SELECT 1 FROM orders AS o WHERE o.customer_id = c.id)
ORDER BY c.id;
```

ลูกค้า 8 คนจาก 10 คนเคยสั่งซื้อ คนที่ 9 และ 10 ยังไม่เคย

## เพิ่มข้อมูลมากๆ ใน transaction เดียว

ทุกครั้งที่ข้อมูลเปลี่ยน ฐานข้อมูลต้องเขียนลงดิสก์ให้ **แน่ใจ** ว่าไม่หาย แม้ไฟดับตรงนั้น การเขียนให้แน่ใจนี้ (รอจนดิสก์ยืนยันว่าเก็บแล้ว) ช้ากว่าการคิดในหน่วยความจำมาก

ถ้าไม่ได้เขียน `BEGIN` เอง แต่ละคำสั่ง `INSERT` คือ transaction ของมันเอง เพิ่ม 10,000 แถวด้วย 10,000 คำสั่งก็ต้องเขียนให้แน่ใจ 10,000 ครั้ง แต่ถ้าครอบด้วย `BEGIN ... COMMIT` ([บทที่ 19](19-transactions.html)) ทั้งหมดเป็น transaction เดียว เขียนให้แน่ใจ **ครั้งเดียวตอน COMMIT** จึงเร็วกว่ากันหลายเท่าตัว:

```sql
BEGIN;
INSERT INTO category (name) VALUES ('Fruit');
INSERT INTO category (name) VALUES ('Frozen');
INSERT INTO category (name) VALUES ('Household');
COMMIT;
SELECT id, name FROM category ORDER BY id;
```

ได้หมวดใหม่ 3 หมวด รวมเป็น 7 หมวด ข้อดีอีกข้อ: ถ้ามีแถวไหนผิดกลางทาง สั่ง `ROLLBACK` แล้วไม่มีแถวไหนเข้าไปเลย ไม่ค้างครึ่งๆ กลางๆ

`INSERT` คำสั่งเดียวที่มีหลายแถวใน `VALUES` หรือ `INSERT ... SELECT` ก็เป็น transaction เดียวเช่นกัน:

```sql
INSERT INTO category (name) VALUES ('Pet'), ('Garden');
```

> [!TIP]
> โปรแกรมที่นำเข้าข้อมูลจากไฟล์ เช่น CSV หมื่นแถว ให้เปิด `BEGIN` ก่อนวนลูป `INSERT` แล้ว `COMMIT` ครั้งเดียวตอนจบ ถ้าข้อมูลเป็นล้านแถว จะ `COMMIT` ทุกๆ หมื่นแถวก็ได้ ไม่ต้องเขียนลงดิสก์ทุกแถว

## VACUUM: จัดไฟล์ให้แน่น

เวลาลบแถวไปมากๆ ไฟล์ฐานข้อมูลไม่เล็กลงเอง ที่ว่างที่เหลือถูกจำไว้ใช้กับข้อมูลใหม่ทีหลัง ข้อมูลอาจกระจัดกระจายไปทั่วไฟล์ด้วย `VACUUM` เขียนฐานข้อมูลใหม่ทั้งไฟล์ ให้แน่นและเรียงเป็นระเบียบ ไฟล์จะเล็กลงเท่าที่ข้อมูลมีจริง:

```sql
VACUUM;
```

`VACUUM` ไม่ได้เปลี่ยนข้อมูลแม้แต่แถวเดียว แต่ต้องอ่านและเขียนทั้งไฟล์ ไฟล์ใหญ่ก็ใช้เวลานาน และระหว่างนั้นโปรแกรมอื่นเขียนไม่ได้ จึงควรทำนานๆ ครั้ง เช่น หลังลบข้อมูลเก่าออกไปเยอะๆ ในช่วงที่ไม่มีใครใช้งาน ไม่ต้องทำทุกวัน

> [!TRY]
> 1. เขียนคิวรีหาลูกค้าที่สมัครในปี 2026 (`joined`) โดยไม่ใช้ฟังก์ชันกับคอลัมน์ `joined` เพื่อให้ index ช่วยได้ (สร้าง index ให้ `joined` ด้วย) เรียงตาม `id`
> 2. ถามว่ามีสินค้าที่ของหมด (`stock = 0`) อยู่หรือไม่ ด้วย `EXISTS`
> 3. เพิ่มหมวด `Toys` และ `Books` ใน transaction เดียว แล้วนับว่าตอนนี้มีกี่หมวด

```sql answer
CREATE INDEX customer_joined ON customer(joined);
SELECT id, name, joined FROM customer
WHERE joined >= '2026-01-01' AND joined < '2027-01-01'
ORDER BY id;

SELECT EXISTS (SELECT 1 FROM product WHERE stock = 0) AS sold_out;

BEGIN;
INSERT INTO category (name) VALUES ('Toys');
INSERT INTO category (name) VALUES ('Books');
COMMIT;
SELECT count(*) FROM category;
```
