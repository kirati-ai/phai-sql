# LEFT JOIN และ JOIN แบบอื่น

:: เก็บแถวที่หาคู่ไม่เจอไว้ด้วย เพื่อตอบคำถามว่า ใครยังไม่เคยซื้อ สินค้าไหนขายไม่ออก

## LEFT JOIN เก็บทุกแถวของตารางซ้าย

บทที่ 11 เห็นแล้วว่า `JOIN` (inner) ทิ้งแถวที่หาคู่ไม่เจอ ลูกค้า 10 คน แต่ต่อกับใบสั่งซื้อแล้วเหลือ 8 คน บางคำถามต้องการแถวที่ไม่มีคู่ด้วย เช่น "ลูกค้าทุกคน พร้อมใบสั่งซื้อของเขา (ถ้ามี)"

`LEFT JOIN` (หรือ `LEFT OUTER JOIN`) เก็บ **ทุกแถวของตารางซ้าย** (ตารางที่อยู่หลัง `FROM`) แถวไหนหาคู่ในตารางขวาไม่เจอ คอลัมน์ของตารางขวาจะเป็น `NULL`:

```sql
SELECT c.id, c.name, o.id AS order_id, o.status
FROM customer c
LEFT JOIN orders o ON o.customer_id = c.id
ORDER BY c.id, o.id;
```

ได้ 17 แถว ใบสั่งซื้อ 15 ใบ บวกลูกค้าอีก 2 คนที่ไม่เคยสั่งเลย (`Tawan Rungruang` กับ `Lalita Meesuk`) สองคนนี้มี `order_id` และ `status` เป็น `NULL` แปลว่า "ไม่มีใบสั่งซื้อมาคู่"

คำว่า ซ้าย กับ ขวา หมายถึงตำแหน่งในคำสั่ง ตารางที่เขียนก่อน `LEFT JOIN` คือซ้าย ตารางหลังคือขวา สลับที่กันผลก็เปลี่ยน

## หาสิ่งที่ไม่มีคู่: LEFT JOIN ... WHERE ... IS NULL

แถวที่หาคู่ไม่เจอมีคอลัมน์ของตารางขวาเป็น `NULL` เราจึงกรองเอาเฉพาะแถวเหล่านั้นได้ ลูกค้าที่ไม่เคยสั่งซื้อเลย:

```sql
SELECT c.id, c.name, c.joined
FROM customer c
LEFT JOIN orders o ON o.customer_id = c.id
WHERE o.id IS NULL;
```

สองคนนี้สมัครล่าสุด (พฤษภาคมกับสิงหาคม 2026) ร้านอาจส่งคูปองไปชวนให้ลองซื้อ

สินค้าที่ไม่เคยขายได้เลย ใช้วิธีเดียวกันกับ `product` และ `order_item`:

```sql
SELECT p.id, p.name, p.stock
FROM product p
LEFT JOIN order_item i ON i.product_id = p.id
WHERE i.product_id IS NULL;
```

มีชิ้นเดียว `Highlighter` ไม่เคยมีใครซื้อ

> [!TIP]
> เวลาเช็ก `IS NULL` ให้เลือกคอลัมน์ของตารางขวาที่ **ไม่มีทางเป็น NULL** ในข้อมูลจริง เช่น คีย์หลักหรือคอลัมน์ที่ใช้จับคู่ แบบนั้น `NULL` จะแปลว่า "ไม่มีคู่" อย่างเดียว ถ้าเลือกคอลัมน์ที่บางแถวเป็น `NULL` อยู่แล้ว ผลจะปนแถวที่มีคู่เข้ามาด้วย

## นับให้ได้ศูนย์: count(คอลัมน์) ไม่ใช่ count(*)

นับใบสั่งซื้อของลูกค้าทุกคน รวมคนที่ไม่เคยสั่ง ต้องใช้ `LEFT JOIN` กับ `GROUP BY` และต้องเลือกให้ถูกว่านับอะไร:

```sql
SELECT c.name, count(*) AS wrong, count(o.id) AS orders
FROM customer c
LEFT JOIN orders o ON o.customer_id = c.id
GROUP BY c.id, c.name
ORDER BY c.id;
```

ลูกค้าสองคนสุดท้าย `count(*)` ได้ 1 เพราะเขามีหนึ่งแถว (แถวที่มี `NULL`) แต่ `count(o.id)` ได้ 0 ถูกต้อง เพราะ `count(คอลัมน์)` ไม่นับ `NULL` ตามที่เรียนในบทที่ 9

## เงื่อนไขใน ON หรือใน WHERE

กับ `JOIN` ธรรมดา จะใส่เงื่อนไขใน `ON` หรือ `WHERE` ผลเหมือนกัน แต่กับ `LEFT JOIN` ต่างกันมาก สมมติอยากได้ "ลูกค้าทุกคน กับใบที่จ่ายแล้ว (`paid`) ของเขา" ถ้าเขียนแบบนี้:

```sql
SELECT c.name, o.id AS order_id, o.status
FROM customer c
LEFT JOIN orders o ON o.customer_id = c.id
WHERE o.status = 'paid'
ORDER BY c.id, o.id;
```

ได้ 8 แถว คือใบ `paid` 8 ใบของลูกค้า 6 คน ลูกค้าที่ไม่มีใบ `paid` หายไปหมด เพราะ `WHERE` ทำงาน *หลัง* การต่อ แถวที่มี `o.status` เป็น `NULL` ไม่ผ่าน `o.status = 'paid'` `LEFT JOIN` เลยกลายเป็น `JOIN` ธรรมดาไปโดยไม่รู้ตัว

ย้ายเงื่อนไขไปไว้ใน `ON` เงื่อนไขจะเป็นส่วนหนึ่งของการ *หาคู่* แทน:

```sql
SELECT c.name, o.id AS order_id, o.status
FROM customer c
LEFT JOIN orders o ON o.customer_id = c.id AND o.status = 'paid'
ORDER BY c.id, o.id;
```

ได้ 12 แถว ลูกค้าครบทั้ง 10 คน ใบ `paid` 8 ใบ บวกอีก 4 คนที่ไม่มีใบ `paid` ซึ่งได้ `NULL`

> [!WARN]
> กับ `LEFT JOIN` เงื่อนไขของ **ตารางขวา** ให้ใส่ใน `ON` เงื่อนไขของ **ตารางซ้าย** (เช่น เฉพาะลูกค้ากรุงเทพฯ) ใส่ใน `WHERE` ถ้าเห็นคอลัมน์ของตารางขวาใน `WHERE` ที่ไม่ใช่ `IS NULL` ให้สงสัยไว้ก่อนว่าผิด

## RIGHT JOIN และ FULL JOIN

`RIGHT JOIN` กลับข้างกับ `LEFT JOIN` เก็บทุกแถวของตาราง **ขวา** คำสั่งนี้ได้ผลเดียวกับ `customer LEFT JOIN orders` ข้างบน:

```sql
SELECT c.name, o.id AS order_id
FROM orders o
RIGHT JOIN customer c ON c.id = o.customer_id
ORDER BY c.id, o.id;
```

คนส่วนใหญ่เขียน `LEFT JOIN` แล้วเอาตารางที่อยากเก็บครบไว้ซ้าย อ่านง่ายกว่า `RIGHT JOIN` จึงไม่ค่อยได้ใช้

`FULL JOIN` (หรือ `FULL OUTER JOIN`) เก็บทุกแถวของ **ทั้งสองข้าง** ลองสร้างตารางค่าส่งตามเมืองดู ร้านส่งได้ 4 เมือง ซึ่งไม่ตรงกับเมืองของลูกค้าทั้งหมด:

```sql
CREATE TABLE delivery (city TEXT PRIMARY KEY, fee INTEGER);
INSERT INTO delivery VALUES ('Bangkok', 30), ('Chiang Mai', 50), ('Phuket', 60), ('Hat Yai', 60);
```

```sql
SELECT c.name, c.city, d.city AS delivery_city, d.fee
FROM customer c
FULL JOIN delivery d ON d.city = c.city
ORDER BY c.id;
```

ได้ 11 แถว ลูกค้าที่ `Khon Kaen` สองคนไม่มีค่าส่ง (ร้านยังไม่ส่งไปที่นั่น) และแถวแรก `Hat Yai` ไม่มีลูกค้า (ร้านส่งได้ แต่ยังไม่มีใครอยู่) `NULL` มาก่อนค่าอื่นเวลาเรียง แถวนี้จึงอยู่บนสุด

> [!NOTE]
> SQLite รับ `RIGHT JOIN` และ `FULL JOIN` ตั้งแต่รุ่น 3.39 (ปี 2022) phai-sql ทำได้ทั้งคู่ ถ้าใช้ SQLite รุ่นเก่ากว่านั้นจะได้ error

## Self join: ต่อตารางกับตัวเอง

ตารางเดียวกันต่อกับตัวเองได้ แค่ตั้งชื่อย่อสองชื่อให้แยกกัน เช่น จับคู่ลูกค้าที่อยู่เมืองเดียวกัน (อาจให้มาซื้อของด้วยกันแล้วส่งรอบเดียว):

```sql
SELECT a.name, b.name AS same_city_as, a.city
FROM customer a
JOIN customer b ON b.city = a.city AND a.id < b.id
ORDER BY a.city, a.id, b.id;
```

`a.id < b.id` ทำให้แต่ละคู่ออกมาครั้งเดียว และไม่จับคู่คนกับตัวเอง ได้ 9 คู่ กรุงเทพฯ มี 4 คน จับคู่ได้ 6 คู่ อีกสามเมืองเมืองละ 1 คู่

## CROSS JOIN: ทุกแถวกับทุกแถว

`CROSS JOIN` จับคู่ทุกแถวของซ้ายกับทุกแถวของขวา ไม่มี `ON` มีประโยชน์เวลาต้องการ "ทุกการผสม" เช่น ตารางเปล่าสำหรับตั้งเป้ายอดขาย ทุกหมวดในทุกเมืองที่ส่งได้:

```sql
SELECT cat.name AS category, d.city
FROM category cat
CROSS JOIN delivery d
ORDER BY cat.id, d.city;
```

4 หมวด × 4 เมือง = 16 แถว ระวังกับตารางใหญ่ ตาราง 1,000 แถวสองตารางได้ล้านแถว

> [!TRY]
> 1. แสดงสินค้าทุกชิ้นกับจำนวนที่ขายได้ทั้งหมด (`sum(i.qty)`) รวมชิ้นที่ไม่เคยขาย เรียงตาม `id`
> 2. ลูกค้าคนไหนบ้างที่ไม่มีใบสั่งซื้อที่จ่ายแล้ว (`paid`) เลยสักใบ
> 3. เมืองไหนในตาราง `delivery` ที่ยังไม่มีลูกค้าเลย

```sql answer
SELECT p.id, p.name, sum(i.qty) AS sold FROM product p LEFT JOIN order_item i ON i.product_id = p.id GROUP BY p.id, p.name ORDER BY p.id;
SELECT c.id, c.name FROM customer c LEFT JOIN orders o ON o.customer_id = c.id AND o.status = 'paid' WHERE o.id IS NULL ORDER BY c.id;
SELECT d.city FROM delivery d LEFT JOIN customer c ON c.city = d.city WHERE c.id IS NULL;
```
