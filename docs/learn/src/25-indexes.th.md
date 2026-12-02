# Index: หาแถวให้เร็ว

:: เหมือนดัชนีท้ายเล่มหนังสือ index คืออะไร ช่วยเมื่อไร ต้องจ่ายอะไร และทำอย่างไรให้มันได้ใช้งาน

## Index คืออะไร

ถ้าอยากหาทุกหน้าที่พูดถึง "ข้าว" ในตำราอาหารเล่มหนา จะอ่านตั้งแต่หน้าแรกถึงหน้าสุดท้ายก็ได้ หรือจะเปิดดัชนีท้ายเล่ม ที่มีคำเรียงตามลำดับพร้อมเลขหน้าก็ได้ ไม่กี่วินาทีแทนที่จะเป็นทั้งบ่าย

ฐานข้อมูลก็ทำแบบเดียวกัน ถ้าไม่มีตัวช่วย `WHERE customer_id = 1` ต้องอ่าน **ทุกแถว** ของ `orders` แล้วทดสอบทีละแถว (เรียกว่า *scan*) มี 15 ใบสั่งซื้อไม่มีใครรู้สึก แต่ถ้ามี 15 ล้านใบ โปรแกรมจะรอนาน **index** (ดัชนี) คือรายการที่ฐานข้อมูลเก็บไว้ข้างตาราง เป็นค่าของคอลัมน์ **เรียงตามลำดับ** พร้อมบอกว่ามาจากแถวไหน ในรายการที่เรียงแล้ว ฐานข้อมูลกระโดดไปหาค่าที่ต้องการได้ทันที (เรียกว่า *search*) เหมือนเราเปิดหาคำในพจนานุกรมโดยไม่ต้องอ่านทั้งเล่ม

สองเรื่องที่ควรจำไว้ตั้งแต่แรก:

- **index ไม่เคยเปลี่ยนผลลัพธ์** ได้แถวเดิมทุกแถว แค่เร็วขึ้น จึงเพิ่มหรือลบ index ได้ทุกเมื่อ
- `INTEGER PRIMARY KEY` ของตาราง (`id` ของทุกตารางในร้าน) คือลำดับที่ตารางเก็บแถวอยู่แล้ว หาด้วย `id` จึงเร็วโดยไม่ต้องมี index

## CREATE INDEX

การหาใบสั่งซื้อของลูกค้าคนหนึ่ง เป็นงานที่ร้านทำทั้งวัน สร้าง index ให้ `orders.customer_id`:

```sql
CREATE INDEX idx_orders_customer ON orders (customer_id);
SELECT id, ordered, status FROM orders WHERE customer_id = 1;
```

ตั้งชื่อ index ได้ตามใจ ที่นิยมคือ `idx_` ตามด้วยชื่อตารางและคอลัมน์ ชื่อจะได้บอกว่ามันคืออะไร คำสั่ง SELECT เขียนเหมือนเดิมทุกตัวอักษร เราไม่ต้องเอ่ยชื่อ index ใน `SELECT` เลย ฐานข้อมูลเลือกใช้เอง

ผลลัพธ์จะไม่ต่างจากเดิม นั่นคือตั้งใจ ถ้าอยากเห็นว่าฐานข้อมูลหาแถวด้วยวิธีไหน SQLite มีคำสั่ง `EXPLAIN QUERY PLAN` แต่ phai-sql ยังไม่มีคำสั่งนี้ ใน **Phai Database Studio** ใช้ *Display Plan* ดูแผนการทำงาน (plan) ของคำสั่งได้ นี่คือสิ่งที่ SQLite บอกสำหรับคำสั่งนี้ ก่อนและหลังมี index:

```sql norun
-- ก่อน CREATE INDEX: อ่านทุกแถว
SCAN orders
-- หลังจากนั้น: กระโดดไปที่ customer_id = 1 ใน index
SEARCH orders USING INDEX idx_orders_customer (customer_id=?)
```

`SCAN` คืออ่านทั้งตาราง `SEARCH ... USING INDEX` คือไปถึงแถวที่ต้องการทันที กับตารางใหญ่ นี่คือความต่างระหว่างหลายวินาทีกับเสี้ยววินาที

## ดู index ที่มี: PRAGMA index_list และ index_info

`PRAGMA index_list(ตาราง)` แสดง index ทั้งหมดของตาราง:

```sql
PRAGMA index_list(orders);
```

`unique` เป็น 1 ถ้า index ห้ามค่าซ้ำ `origin` บอกที่มา (`c` คือสร้างด้วย `CREATE INDEX`, `u` คือ `UNIQUE` ในนิยามตาราง, `pk` คือ `PRIMARY KEY` ที่ไม่ใช่ `INTEGER PRIMARY KEY`) และ `partial` เป็น 1 ถ้า index มี `WHERE` บาง index ฐานข้อมูลสร้างให้เอง คีย์ของ `order_item` มีสองคอลัมน์ จึงได้ index มาหนึ่งตัว:

```sql
PRAGMA index_list(order_item);
```

`PRAGMA index_info(index)` บอกว่า index เก็บคอลัมน์ไหนบ้าง เรียงตามลำดับ:

```sql
PRAGMA index_info(sqlite_autoindex_order_item_1);
```

## UNIQUE INDEX

`UNIQUE INDEX` คือ index ที่ตั้งกฎไปด้วย ห้ามสองแถวมีค่าเดียวกัน ลูกค้าสองคนไม่ควรใช้เบอร์โทรเดียวกัน:

```sql
CREATE UNIQUE INDEX idx_customer_phone ON customer (phone);
```

ตอนนี้ลูกค้าคนที่สองที่ใช้เบอร์ของสมชายจะถูกปฏิเสธ:

```sql error
INSERT INTO customer (id, name, phone) VALUES (11, 'Test Person', '081-234-5678');
```

`NULL` ไม่เท่ากับอะไรเลย แม้แต่ `NULL` ด้วยกัน หลายแถวจึงไม่มีเบอร์โทรได้ อนันต์กับศิริพรมีเบอร์เป็น `NULL` ทั้งคู่ และ index ก็สร้างได้ไม่มีปัญหา แต่ถ้าข้อมูลเดิมมีค่าซ้ำอยู่แล้ว จะสร้าง index ไม่ได้เลย ลูกค้าหลายคนอยู่กรุงเทพฯ:

```sql error
CREATE UNIQUE INDEX idx_customer_city ON customer (city);
```

## Index หลายคอลัมน์: ลำดับสำคัญ

index เก็บได้หลายคอลัมน์ ลองนึกถึงสมุดโทรศัพท์ที่เรียงตาม **นามสกุล แล้วตามด้วยชื่อ** หา "ใจดี สมชาย" เร็ว หาทุกคนที่นามสกุล "ใจดี" ก็เร็ว เพราะอยู่ติดกันหมด แต่หาทุกคนที่ชื่อ "สมชาย" ต้องอ่านทั้งเล่ม เพราะสมชายกระจายอยู่ในทุกนามสกุล

index บน `(status, ordered)` ก็ทำงานแบบเดียวกัน เรียงตามสถานะ แล้วในแต่ละสถานะเรียงตามวันที่:

```sql
CREATE INDEX idx_orders_status_ordered ON orders (status, ordered);
SELECT id, customer_id, ordered FROM orders
WHERE status = 'paid' AND ordered >= '2026-11-01';
```

แผนของ SQLite สำหรับคำถามสามแบบ:

```sql norun
-- status = 'paid' AND ordered >= '2026-11-01': ใช้ทั้งสองคอลัมน์
SEARCH orders USING INDEX idx_orders_status_ordered (status=? AND ordered>?)
-- status = 'paid' อย่างเดียว: คอลัมน์แรกก็พอ
SEARCH orders USING INDEX idx_orders_status_ordered (status=?)
-- ordered >= '2026-11-01' อย่างเดียว: เหมือนหาชื่อต้น กระจายไปหมด
SCAN orders
```

สรุปว่า ให้คอลัมน์ที่ทดสอบด้วย `=` อยู่ก่อน แล้วตามด้วยคอลัมน์ที่ทดสอบเป็นช่วง (`>`, `<`, `BETWEEN`) และ index บน `(a, b)` ใช้กับคำถามเรื่อง `a` อย่างเดียวได้ด้วย ไม่ต้องมี index บน `a` แยกอีกตัว

## Index ช่วยอะไร และต้องจ่ายอะไร

index ช่วยทุกที่ที่ฐานข้อมูลต้องหาแถวจากค่า:

- **`WHERE`** เช่น `customer_id = 1`, `ordered BETWEEN ...`, `name = ...`
- **`JOIN`** การ JOIN ด้วยคอลัมน์ที่มี index หาแถวที่จับคู่ได้ด้วยการ search การ JOIN `order_item` กับ `orders` ด้วย `order_id` เร็ว เพราะ `order_id` เป็นคอลัมน์แรกของคีย์ `order_item` คอลัมน์ foreign key จึงเป็นที่คลาสสิกสำหรับ index (บทที่ 22)
- **`ORDER BY`** แถวที่อ่านผ่าน index ออกมาเรียงแล้ว สำหรับ `WHERE status = 'paid' ORDER BY ordered` index ข้างบนให้ใบสั่งซื้อที่จ่ายแล้วเรียงตามวันที่มาเลย ไม่ต้องเรียงใหม่

ส่วนสิ่งที่ต้องจ่าย:

- **ทุกการเขียนต้องจ่าย** ทุก `INSERT` ทุก `DELETE` และทุก `UPDATE` ที่แก้คอลัมน์ที่มี index ต้องแก้ทั้งตาราง *และ index ทุกตัวของมัน* มี 5 index ก็เขียน 6 ที่
- **พื้นที่** index แต่ละตัวคือสำเนาของคอลัมน์ของมัน เก็บอยู่ในไฟล์

index จึงคุ้มกับคอลัมน์ที่ค้นบ่อยในตารางใหญ่ ตาราง 50 แถวไม่ต้องมี คอลัมน์ที่ไม่เคยใช้ค้นก็ไม่ต้องมี คอลัมน์ที่มีค่าต่างกันไม่กี่ค่า (`status` มีสามค่า) ทำ index ตัวเดียวก็ช่วยได้น้อย เพราะค่าหนึ่งค่ายังเจอแถวตั้งหนึ่งในสามของตาราง

> [!TIP]
> เริ่มจากไม่มี index เพิ่ม เมื่อคำสั่งไหนช้า ดูแผนของมัน (*Display Plan* ใน Phai Database Studio) ถ้าเห็น `SCAN` กับตารางใหญ่ การสร้าง index บนคอลัมน์ใน `WHERE` หรือ `JOIN` ของคำสั่งนั้นมักแก้ได้ แล้วลบ index ที่ไม่มีอะไรใช้ทิ้ง

## นิพจน์ที่ทำให้ index ใช้ไม่ได้

index เก็บค่าของคอลัมน์ตามที่มันเป็น ถ้า `WHERE` เอาคอลัมน์ไปใส่ฟังก์ชันหรือคำนวณ ฐานข้อมูลต้องคำนวณทุกแถว จึงใช้ index ไม่ได้:

```sql
CREATE INDEX idx_orders_ordered ON orders (ordered);
SELECT id, ordered FROM orders WHERE substr(ordered, 1, 7) = '2026-10';
```

คำถามเดียวกัน แต่ปล่อยคอลัมน์ไว้เปล่าๆ:

```sql
SELECT id, ordered FROM orders
WHERE ordered >= '2026-10-01' AND ordered < '2026-11-01';
```

ได้ 6 แถวเหมือนกัน แต่แผนของ SQLite ต่างกัน:

```sql norun
-- substr(ordered, 1, 7) = '2026-10'
SCAN orders USING COVERING INDEX idx_orders_ordered
-- ordered >= '2026-10-01' AND ordered < '2026-11-01'
SEARCH orders USING COVERING INDEX idx_orders_ordered (ordered>? AND ordered<?)
```

(*Covering* แปลว่าทุกอย่างที่คำสั่งต้องใช้อยู่ใน index แล้ว ไม่ต้องอ่านตารางเลย แบบแรกยังต้องอ่าน index ทั้งตัว แบบที่สองอ่านแค่เดือนตุลาคม)

ตัวการที่พบบ่อย และวิธีแก้:

| ทำให้ใช้ index ไม่ได้ | ใช้ index ได้ |
|---|---|
| `substr(ordered, 1, 7) = '2026-10'` | `ordered >= '2026-10-01' AND ordered < '2026-11-01'` |
| `strftime('%Y', joined) = '2025'` | `joined >= '2025-01-01' AND joined < '2026-01-01'` |
| `price * 1.07 > 100` | `price > 100 / 1.07` |
| `name LIKE '%Chaiya'` (ขึ้นต้นด้วย `%`) | แก้ไม่ได้ ค้นจากต้นข้อความแทน หรือใช้เครื่องมือค้นข้อความ |

> [!TIP]
> `LIKE 'Pim%'` (ข้อความคงที่ขึ้นก่อน `%`) ใช้ index ได้ แต่ต้องเป็น index ที่เทียบแบบไม่สนตัวพิมพ์เล็กใหญ่ `COLLATE NOCASE` เพราะ `LIKE` ไม่สนตัวพิมพ์ เช่น `CREATE INDEX idx_customer_city ON customer (city COLLATE NOCASE)` แล้ว `city LIKE 'Chiang%'` จะไปตรงช่วงนั้นเลย แผนของ SQLite บอกว่า `SEARCH ... (city>? AND city<?)` ส่วน `GLOB 'Chiang*'` สนตัวพิมพ์ จึงใช้ index ธรรมดาได้

ถ้าต้องค้นด้วยนิพจน์จริงๆ index เก็บตัวนิพจน์ได้เลย:

```sql
CREATE INDEX idx_customer_lower_name ON customer (lower(name));
SELECT id, name FROM customer WHERE lower(name) = 'pim chaiya';
```

แผนของ SQLite ตอนนี้บอกว่า `SEARCH customer USING INDEX idx_customer_lower_name (<expr>=?)` แต่ `WHERE` ต้องใช้นิพจน์เดียวกันเป๊ะ คือ `lower(name)`

> [!WARN]
> อย่าสร้าง index ทุกคอลัมน์ "เผื่อไว้" ทุกตัวทำให้การแก้ตารางช้าลงทุกครั้ง และคำสั่งส่วนใหญ่ไม่ได้ใช้มันเลย สร้าง index ให้คอลัมน์ที่คำสั่งช้าๆ ค้นจริง และดูแผนทั้งก่อนและหลัง

## DROP INDEX

index ที่ไม่มีใครใช้ มีแต่ค่าใช้จ่าย ลบได้ด้วยชื่อของมัน ตารางและแถวไม่ถูกแตะเลย:

```sql
DROP INDEX idx_orders_status_ordered;
PRAGMA index_list(orders);
```

index ที่มาจาก `UNIQUE` หรือ `PRIMARY KEY` ของตารางเอง (พวก `sqlite_autoindex_...`) ลบด้วยวิธีนี้ไม่ได้ มันหายไปเมื่อสร้างตารางใหม่โดยไม่มีกฎนั้นเท่านั้น (บทที่ 23)

> [!TRY]
> 1. สร้าง index บน `order_item (product_id)` แล้วแสดง index ทั้งหมดของ `order_item`
> 2. คำสั่งนี้หาลูกค้าที่สมัครในปี 2025 แต่ใช้ index บน `joined` ไม่ได้ `WHERE strftime('%Y', joined) = '2025'` เขียนใหม่ให้ใช้ index ได้ แล้วแสดงชื่อลูกค้าเหล่านั้น
> 3. สร้าง `UNIQUE INDEX` บน `product (name)` แล้วดูคอลัมน์ของมันด้วย `PRAGMA index_info`

```sql answer
CREATE INDEX idx_order_item_product ON order_item (product_id);
PRAGMA index_list(order_item);

SELECT name, joined FROM customer
WHERE joined >= '2025-01-01' AND joined < '2026-01-01';

CREATE UNIQUE INDEX idx_product_name ON product (name);
PRAGMA index_info(idx_product_name);
```
