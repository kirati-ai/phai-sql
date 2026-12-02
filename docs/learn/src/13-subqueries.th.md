# Subquery: คำสั่งซ้อนในคำสั่ง

:: ใช้ผลของ SELECT หนึ่งเป็นส่วนหนึ่งของอีก SELECT หนึ่ง สินค้าที่แพงกว่าค่าเฉลี่ย ลูกค้าที่เคยซื้อ

## Subquery ที่ได้ค่าเดียว

บทที่ 9 ลองหา "สินค้าที่แพงกว่าราคาเฉลี่ย" แล้วได้ error เพราะใช้ `avg()` ใน `WHERE` ไม่ได้ ทางแก้คือแยกเป็นสองคำถาม: ราคาเฉลี่ยเท่าไร แล้วสินค้าไหนแพงกว่านั้น คำถามแรกเขียนเป็น `SELECT` ในวงเล็บ ซ้อนไว้ในคำถามที่สองได้เลย:

```sql
SELECT name, price
FROM product
WHERE price > (SELECT avg(price) FROM product)
ORDER BY price;
```

`SELECT` ในวงเล็บเรียกว่า **subquery** (คำสั่งย่อย) ฐานข้อมูลคิดมันก่อนได้ 57.5 แล้วใช้ค่านั้นเหมือนเราพิมพ์ `WHERE price > 57.5` เอง ได้สินค้า 4 ชิ้น

subquery แบบนี้ได้ผล **ค่าเดียว** (หนึ่งแถว หนึ่งคอลัมน์) เรียกว่า scalar subquery ใช้ได้ทุกที่ที่ใส่ค่าได้ รวมถึงใน `SELECT`:

```sql
SELECT name, price,
       price - (SELECT avg(price) FROM product) AS above_average
FROM product
ORDER BY above_average DESC
LIMIT 3;
```

ข้อดีอีกอย่าง: ถ้าราคาเปลี่ยน คำสั่งนี้ก็ยังถูก เพราะคิดค่าเฉลี่ยใหม่ทุกครั้ง ไม่ได้จำตัวเลข 57.5 ไว้

## IN (SELECT ...)

บทที่ 4 ใช้ `IN (1, 2, 3)` กับรายการที่พิมพ์เอง แทนรายการด้วย subquery ที่ได้ **หลายแถว หนึ่งคอลัมน์** ก็ได้ เช่น สินค้าในหมวด `Snacks` โดยไม่ต้องรู้ว่าหมวดนี้เลขอะไร:

```sql
SELECT name, price
FROM product
WHERE category_id IN (SELECT id FROM category WHERE name = 'Snacks');
```

ลูกค้าที่สั่งซื้อในเดือนพฤศจิกายน 2026:

```sql
SELECT id, name, city
FROM customer
WHERE id IN (SELECT customer_id FROM orders WHERE ordered >= '2026-11-01')
ORDER BY id;
```

5 คน ถึงลูกค้าบางคนจะสั่งหลายใบในเดือนนั้น ชื่อก็ออกมาแค่ครั้งเดียว เพราะ `IN` แค่ถามว่า "อยู่ในรายการไหม" ต่างจาก `JOIN` ที่จะได้แถวซ้ำตามจำนวนใบ

## EXISTS และ NOT EXISTS

`EXISTS (SELECT ...)` เป็นจริงเมื่อ subquery ได้ **อย่างน้อยหนึ่งแถว** ไม่สนว่าแถวนั้นมีค่าอะไร ลูกค้าที่เคยสั่งซื้อสินค้าหมวดเครื่องเขียน (`category_id = 4`):

```sql
SELECT c.id, c.name
FROM customer c
WHERE EXISTS (
  SELECT 1
  FROM orders o
  JOIN order_item i ON i.order_id = o.id
  JOIN product p ON p.id = i.product_id
  WHERE o.customer_id = c.id AND p.category_id = 4
)
ORDER BY c.id;
```

ได้ 3 คน ใน subquery มี `c.id` ซึ่งเป็นคอลัมน์ของคำสั่ง *ข้างนอก* ฐานข้อมูลจึงคิด subquery ใหม่สำหรับลูกค้าแต่ละคน ("คนนี้มีใบสั่งซื้อเครื่องเขียนไหม") `SELECT 1` เป็นธรรมเนียม เพราะ `EXISTS` ไม่ได้ดูค่า ดูแค่ว่ามีแถวหรือไม่

`NOT EXISTS` กลับกัน สินค้าที่ไม่เคยขายได้ (ผลเดียวกับ `LEFT JOIN ... IS NULL` ในบทที่ 12):

```sql
SELECT id, name
FROM product p
WHERE NOT EXISTS (SELECT 1 FROM order_item i WHERE i.product_id = p.id);
```

## Correlated subquery: subquery ที่อ้างถึงแถวข้างนอก

subquery ที่ใช้คอลัมน์ของคำสั่งข้างนอก (แบบ `c.id` ข้างบน) เรียกว่า **correlated subquery** มันถูกคิดใหม่สำหรับทุกแถว จึงตอบคำถามแบบ "เทียบกับกลุ่มของตัวเอง" ได้ เช่น สินค้าที่แพงกว่าราคาเฉลี่ย *ของหมวดตัวเอง*:

```sql
SELECT p.name, p.category_id, p.price
FROM product p
WHERE p.price > (SELECT avg(x.price) FROM product x WHERE x.category_id = p.category_id)
ORDER BY p.category_id, p.price;
```

ตาราง `product` ถูกใช้สองครั้ง จึงต้องตั้งชื่อย่อแยกกัน (`p` ข้างนอก `x` ข้างใน) สำหรับสินค้าแต่ละชิ้น subquery คิดค่าเฉลี่ยของหมวดนั้น ได้ 6 ชิ้น เช่น `Notebook` 30 บาท แพงกว่าเฉลี่ยของเครื่องเขียน (23.33) แม้จะถูกกว่าค่าเฉลี่ยทั้งร้าน

correlated subquery ใน `SELECT` ก็ได้ เช่น นับใบสั่งซื้อของลูกค้าแต่ละคน:

```sql
SELECT c.name,
       (SELECT count(*) FROM orders o WHERE o.customer_id = c.id) AS orders
FROM customer c
ORDER BY orders DESC, c.name;
```

ได้ครบ 10 คน คนที่ไม่เคยสั่งได้ 0 พอดี (ไม่ต้องระวังเรื่อง `count(*)` แบบในบทที่ 12 เพราะ subquery นับแถวของ `orders` จริงๆ)

> [!TIP]
> correlated subquery อ่านง่าย แต่ถูกคิดซ้ำทุกแถว กับตารางใหญ่อาจช้า ถ้าเขียนเป็น `JOIN` กับ `GROUP BY` ได้ก็มักเร็วกว่า บทที่ 34 จะพูดเรื่องความเร็วอีกครั้ง

## Subquery ใน FROM

ผลของ `SELECT` ก็เป็นตารางหนึ่ง จึงใส่ไว้หลัง `FROM` ได้ เรียกว่า **derived table** ต้องตั้งชื่อย่อให้ มีประโยชน์เวลาต้องสรุปสองชั้น เช่น "ยอดเฉลี่ยต่อใบสั่งซื้อ" ต้องรวมยอดแต่ละใบก่อน แล้วค่อยเฉลี่ย:

```sql
SELECT count(*) AS orders, round(avg(total), 2) AS average_order, max(total) AS biggest
FROM (
  SELECT order_id, sum(qty * price) AS total
  FROM order_item
  GROUP BY order_id
) AS t;
```

ใบสั่งซื้อ 15 ใบ เฉลี่ยใบละ 229.33 บาท ใบใหญ่สุด 490 บาท ฟังก์ชันสรุปผลซ้อนกันตรงๆ แบบ `avg(sum(...))` ไม่ได้ ต้องใช้ subquery แบบนี้ (หรือ `WITH` ในบทที่ 26 ซึ่งอ่านง่ายกว่า)

## กับดัก NOT IN กับ NULL

`NOT IN (SELECT ...)` ดูเหมือนใช้แทน `NOT EXISTS` ได้ แต่ถ้า subquery มี `NULL` ปนมาแม้แต่ค่าเดียว ผลจะผิดแบบเงียบๆ ลองเพิ่มหมวดใหม่ที่ยังไม่มีสินค้า แล้วหาหมวดที่ไม่มีสินค้า:

```sql
INSERT INTO category (id, name) VALUES (5, 'Gifts');
SELECT name FROM category WHERE id NOT IN (SELECT category_id FROM product);
```

ได้ `Gifts` ถูกต้อง ทีนี้เพิ่มสินค้าที่ลืมใส่หมวด (`category_id` เป็น `NULL`):

```sql
INSERT INTO product (id, name, price, stock) VALUES (13, 'Gift Card', 100, 50);
SELECT name FROM category WHERE id NOT IN (SELECT category_id FROM product);
```

ไม่มีแถวเลย ทั้งที่ `Gifts` ก็ยังไม่มีสินค้าเหมือนเดิม เพราะ `5 NOT IN (1, 2, 3, 4, NULL)` แปลว่า `5 <> 1 AND ... AND 5 <> NULL` และ `5 <> NULL` ได้ `NULL` (ไม่รู้) ทั้งก้อนจึงไม่เป็นจริง

`NOT EXISTS` ไม่ติดกับดักนี้:

```sql
SELECT name FROM category c
WHERE NOT EXISTS (SELECT 1 FROM product p WHERE p.category_id = c.id);
```

> [!WARN]
> ใช้ `NOT EXISTS` แทน `NOT IN (SELECT ...)` เป็นนิสัย หรือถ้าจะใช้ `NOT IN` ให้ใส่ `WHERE คอลัมน์ IS NOT NULL` ใน subquery เสมอ `IN` (ไม่มี NOT) ไม่มีปัญหานี้

> [!TRY]
> 1. ลูกค้าคนไหนบ้างที่สั่งซื้อในเดือนตุลาคม 2026 (ใช้ `IN`)
> 2. ใบสั่งซื้อใบไหนมียอดรวมสูงกว่ายอดเฉลี่ยต่อใบ (ใช้ subquery ใน `FROM` ภายใน subquery ที่ได้ค่าเดียว)
> 3. แสดงชื่อหมวดทุกหมวดกับจำนวนสินค้าในหมวด โดยใช้ correlated subquery ใน `SELECT`

```sql answer
SELECT id, name FROM customer WHERE id IN (SELECT customer_id FROM orders WHERE ordered BETWEEN '2026-10-01' AND '2026-10-31') ORDER BY id;
SELECT order_id, sum(qty * price) AS total FROM order_item GROUP BY order_id HAVING total > (SELECT avg(t) FROM (SELECT sum(qty * price) AS t FROM order_item GROUP BY order_id)) ORDER BY total DESC, order_id;
SELECT c.name, (SELECT count(*) FROM product p WHERE p.category_id = c.id) AS products FROM category c ORDER BY c.id;
```
