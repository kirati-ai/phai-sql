# WITH: ตั้งชื่อให้แต่ละขั้นของคำสั่ง

:: Common table expression แบ่งคำสั่งยาวๆ เป็นขั้นที่มีชื่อ อ่านจากบนลงล่างได้

## คำสั่งที่มีหลายขั้น

บางคำถามต้องทำหลายขั้น ขั้นแรกหายอดรวมของแต่ละใบสั่งซื้อ แล้วเลือกใบที่ยอดสูง แล้วค่อยดูว่าใครสั่ง ถ้าเขียนด้วย subquery ขั้นต่างๆ จะซ้อนกันอยู่ข้างใน ต้องอ่านจากในออกมานอก นี่คือใบสั่งซื้อที่ยอด 300 บาทขึ้นไป เขียนด้วย subquery ใน `FROM`:

```sql
SELECT order_id, total
FROM (
  SELECT order_id, SUM(qty * price) AS total
  FROM order_item
  GROUP BY order_id
)
WHERE total >= 300
ORDER BY total DESC, order_id;
```

`WITH` ให้เราดึงขั้นข้างในออกมา ตั้งชื่อให้ แล้ววางไว้ก่อน:

```sql
WITH order_total AS (
  SELECT order_id, SUM(qty * price) AS total
  FROM order_item
  GROUP BY order_id
)
SELECT order_id, total
FROM order_total
WHERE total >= 300
ORDER BY total DESC, order_id;
```

ได้ 5 แถวเหมือนเดิม `WITH ชื่อ AS (SELECT ...)` สร้าง **common table expression** (CTE) คือผลลัพธ์ที่มีชื่อ ซึ่งคำสั่งที่ตามมาใช้ได้เหมือนเป็นตาราง ตอนนี้คำสั่งอ่านเหมือนสูตรอาหาร "ขั้นแรก `order_total` คือยอดรวมของแต่ละใบ แล้วจาก `order_total` เลือกใบที่ 300 ขึ้นไป"

CTE อยู่ได้แค่ตลอดคำสั่งของมัน ไม่ได้เก็บลงฐานข้อมูล คำสั่งถัดไปมองไม่เห็น `order_total` (ถ้าอยากเก็บคำสั่งไว้ใช้ซ้ำ เครื่องมือที่ใช่คือ view ในบทที่ 30)

## หลายขั้นต่อกัน

หลัง `WITH` ใส่ได้หลายขั้นตามต้องการ คั่นด้วยจุลภาค และแต่ละขั้นใช้ขั้นก่อนหน้าได้ ลูกค้าคนไหนดีที่สุด นับเฉพาะใบสั่งซื้อที่ไม่ได้ยกเลิก:

```sql
WITH
kept AS (
  SELECT id, customer_id FROM orders WHERE status <> 'cancelled'
),
order_total AS (
  SELECT order_id, SUM(qty * price) AS total
  FROM order_item
  GROUP BY order_id
),
spent AS (
  SELECT k.customer_id, COUNT(*) AS orders, SUM(t.total) AS spent
  FROM kept AS k JOIN order_total AS t ON t.order_id = k.id
  GROUP BY k.customer_id
)
SELECT c.name, s.orders, s.spent
FROM spent AS s JOIN customer AS c ON c.id = s.customer_id
ORDER BY s.spent DESC, c.name
LIMIT 5;
```

อ่านจากบนลงล่าง ทีละชื่อ:

1. `kept` ใบสั่งซื้อที่ไม่ได้ยกเลิก
2. `order_total` ยอดรวมของแต่ละใบ
3. `spent` ลูกค้าแต่ละคนมีใบสั่งซื้อที่นับกี่ใบ รวมเป็นเงินเท่าไร (ใช้ `kept` กับ `order_total`)
4. `SELECT` สุดท้ายใส่ชื่อลูกค้า แล้วเอาห้าอันดับแรก

ตรวจแต่ละขั้นแยกกันได้ ใส่ `SELECT * FROM kept` ต่อท้ายส่วน `WITH` แล้วรัน ถ้าคำสั่งยาวๆ ได้คำตอบผิด นี่คือวิธีหาว่าผิดที่ขั้นไหน

> [!TIP]
> ตั้งชื่อขั้นให้บอกว่าหนึ่งแถวคืออะไร เช่น `order_total`, `spent`, `kept` คำสั่งที่แบ่งเป็นขั้นมีชื่อ อีกเดือนกลับมาอ่านก็ยังเข้าใจ แต่ `t1`, `t2`, `t3` ไม่ช่วยเลย

## ใช้ขั้นเดียวกันสองครั้ง

subquery ที่ต้องใช้สองที่ ก็ต้องเขียน (และดูแลให้ถูก) สองครั้ง แต่ CTE เขียนครั้งเดียว ใช้กี่ครั้งก็ได้ ใบสั่งซื้อไหนยอดสูงกว่ายอดเฉลี่ย:

```sql
WITH order_total AS (
  SELECT order_id, SUM(qty * price) AS total
  FROM order_item
  GROUP BY order_id
)
SELECT order_id, total,
       (SELECT round(AVG(total), 2) FROM order_total) AS average
FROM order_total
WHERE total > (SELECT AVG(total) FROM order_total)
ORDER BY total DESC, order_id;
```

`order_total` ถูกใช้สามครั้ง เป็นตารางใน `FROM` และใน subquery สองตัวที่หาค่าเฉลี่ย ใบสั่งซื้อ 7 จาก 15 ใบ ยอดสูงกว่าค่าเฉลี่ย 229.33

CTE ตั้งชื่อคอลัมน์ในวงเล็บหลังชื่อได้ และแถวของมันมาจาก `VALUES` ก็ได้ เท่ากับสร้างตารางเล็กๆ ในคำสั่ง สะดวกเวลามีรายการของที่อยากหา:

```sql
WITH wanted (city) AS (VALUES ('Phuket'), ('Khon Kaen'))
SELECT c.name, c.city
FROM customer AS c JOIN wanted AS w ON w.city = c.city
ORDER BY c.city, c.name;
```

## WITH หน้า INSERT, UPDATE และ DELETE

`WITH` วางหน้าคำสั่งที่แก้ข้อมูลได้ด้วย แล้วขั้นต่างๆ ของมันจะใช้ได้ใน `SELECT` ของ `INSERT` หรือใน `WHERE` และ `SET` ของ `UPDATE` หรือ `DELETE` phai-sql ทำได้เหมือน SQLite ทุกอย่าง

ร้านอยากมีตารางลูกค้า VIP คือคนที่ซื้อไปแล้ว 300 บาทขึ้นไป:

```sql
CREATE TABLE vip (
  customer_id INTEGER PRIMARY KEY REFERENCES customer(id),
  spent       REAL NOT NULL
);
WITH spent AS (
  SELECT o.customer_id, SUM(i.qty * i.price) AS spent
  FROM orders AS o JOIN order_item AS i ON i.order_id = o.id
  WHERE o.status <> 'cancelled'
  GROUP BY o.customer_id
)
INSERT INTO vip (customer_id, spent)
SELECT customer_id, spent FROM spent WHERE spent >= 300;
SELECT * FROM vip;
```

เติมสต็อกสินค้าขายดี สินค้าที่ขายไปแล้ว 10 ชิ้นขึ้นไป เพิ่มสต็อกอีก 50:

```sql
WITH sold AS (
  SELECT product_id, SUM(qty) AS qty
  FROM order_item
  GROUP BY product_id
)
UPDATE product SET stock = stock + 50
WHERE id IN (SELECT product_id FROM sold WHERE qty >= 10);
SELECT id, name, stock FROM product WHERE id IN (7, 10, 11);
```

และเอาคนที่เคยยกเลิกใบสั่งซื้อออกจากรายชื่อ VIP:

```sql
WITH cancelled AS (
  SELECT DISTINCT customer_id FROM orders WHERE status = 'cancelled'
)
DELETE FROM vip
WHERE customer_id IN (SELECT customer_id FROM cancelled);
SELECT * FROM vip;
```

อนันต์ (ลูกค้าหมายเลข 3) ยกเลิกใบสั่งซื้อที่ 14 จึงหลุดจากรายชื่อ เหลือ VIP 5 คน

> [!WARN]
> อย่าตั้งชื่อขั้นให้ซ้ำกับตารางที่ `UPDATE` หรือ `DELETE` กำลังแก้ (`WITH product AS (...) UPDATE product ...`) แต่ละส่วนหมายถึง `product` ตัวไหน SQLite จะแก้ตารางจริงเสมอ แต่ส่วนอื่นอ่านจากขั้นใน WITH ซึ่งอ่านแล้วเข้าใจผิดได้ง่าย ส่วน phai-sql ปฏิเสธคำสั่งแบบนี้ ตั้งชื่อขั้นเป็นของตัวเอง อย่าง `sold` หรือ `cancelled` ข้างบน

## ใช้ WITH เมื่อไร

- คำสั่งมี **หลายขั้น** หายอดรวม แล้วกรอง แล้ว JOIN ตั้งชื่อให้แต่ละขั้น
- ต้องใช้ subquery เดียวกัน **สองครั้งขึ้นไป**
- คำสั่งยาวจนอ่านยาก ลองเขียน subquery ของมันใหม่เป็น CTE ทีละชั้นจากในออกมานอก มักเป็นทางที่เร็วที่สุดที่จะเข้าใจมัน

ถ้าเป็น subquery สั้นๆ ตัวเดียว `WITH` ไม่ได้ช่วยอะไร `WHERE id IN (SELECT ...)` ก็ดีอยู่แล้ว และ `WITH` ยังมีพลังอีกอย่าง คือขั้นที่เรียกใช้ตัวเอง ซึ่งเป็นเรื่องของบทถัดไป

> [!TRY]
> 1. ใช้ CTE หาว่าสินค้าแต่ละหมวดขายไปกี่ชิ้น (ผลรวมของ `qty`) พร้อมชื่อหมวด
> 2. ใช้ CTE ตัวเดียวสองครั้ง แสดงสินค้าที่ราคาสูงกว่าราคาเฉลี่ย
> 3. ใช้ `WITH ... UPDATE` เปลี่ยนใบสั่งซื้อของลูกค้า VIP ที่ยังเป็น `paid` ให้เป็น `shipped` มีกี่ใบที่เปลี่ยน

```sql answer
WITH sold AS (
  SELECT p.category_id, SUM(i.qty) AS items
  FROM order_item AS i JOIN product AS p ON p.id = i.product_id
  GROUP BY p.category_id
)
SELECT c.name, s.items
FROM sold AS s JOIN category AS c ON c.id = s.category_id
ORDER BY s.items DESC;

WITH priced AS (SELECT id, name, price FROM product)
SELECT name, price FROM priced
WHERE price > (SELECT AVG(price) FROM priced)
ORDER BY price DESC;

WITH big AS (SELECT customer_id FROM vip)
UPDATE orders SET status = 'shipped'
WHERE status = 'paid' AND customer_id IN (SELECT customer_id FROM big);
```
