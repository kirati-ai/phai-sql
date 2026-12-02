# สรุปคำสั่งในหน้าเดียว

:: ทุกคำสั่งในคู่มือ แบบสั้นๆ จัดเป็นกลุ่ม แต่ละอันมีตัวอย่างหนึ่งบรรทัดและลิงก์ไปบทที่สอนเรื่องนั้นละเอียด

## ลำดับของคำสั่ง SELECT

หน้านี้ไว้เปิดดูเวลาจำไม่ได้ว่าคำสั่งไหนเขียนอย่างไร ตัวอย่างในตารางใช้ข้อมูลร้านฝึกหัด ลองพิมพ์ดูได้แทบทุกอัน ถ้าอยากรู้ละเอียด กดเลขบทในคอลัมน์สุดท้าย

คิวรีหนึ่งคิวรีใช้ได้หลายส่วนพร้อมกัน แต่ต้อง **เขียนตามลำดับนี้เสมอ** ตัวอย่างนี้หายอดขายของแต่ละหมวด เฉพาะใบสั่งซื้อที่ไม่ถูกยกเลิก เอาเฉพาะหมวดที่ขายได้เกิน 500 บาท เรียงจากมากไปน้อย:

```sql
SELECT c.name AS category, sum(oi.qty * oi.price) AS sales
FROM order_item AS oi
JOIN orders AS o ON o.id = oi.order_id
JOIN product AS p ON p.id = oi.product_id
JOIN category AS c ON c.id = p.category_id
WHERE o.status <> 'cancelled'
GROUP BY c.name
HAVING sum(oi.qty * oi.price) > 500
ORDER BY sales DESC
LIMIT 3;
```

ได้ 3 หมวด `Stationery` ขายได้มากที่สุด 1,065 บาท หมวด `Drinks` (610 บาท) ก็ผ่าน `HAVING` เหมือนกัน แต่ถูก `LIMIT 3` ตัดออก

ฐานข้อมูลไม่ได้ทำตามลำดับที่เขียน แต่ทำตามลำดับในตารางนี้ รู้ไว้แล้วจะเข้าใจว่าทำไมกรองด้วย `sum()` ใน `WHERE` ไม่ได้ (ตอนนั้นยังไม่ได้จัดกลุ่ม ต้องใช้ `HAVING`) และทำไม `ORDER BY` ใช้ชื่อเล่น (alias) ที่ตั้งใน `SELECT` ได้:

| ลำดับ | ส่วน | ทำอะไร |
|---|---|---|
| 1 | `FROM` / `JOIN` | รวบรวมแถวจากตาราง |
| 2 | `WHERE` | กรองทีละแถว |
| 3 | `GROUP BY` | จัดกลุ่ม |
| 4 | `HAVING` | กรองทีละกลุ่ม |
| 5 | `SELECT` | คำนวณคอลัมน์ที่จะแสดง (ชื่อเล่นเกิดตรงนี้) |
| 6 | `ORDER BY` | เรียงลำดับ |
| 7 | `LIMIT` / `OFFSET` | ตัดเอาเฉพาะบางแถว |

## อ่าน กรอง และเรียง

### อ่านข้อมูล

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| เลือกคอลัมน์ | `SELECT name, price FROM product;` | [2](02-select.html) |
| ทุกคอลัมน์ | `SELECT * FROM category;` | [2](02-select.html) |
| ตัดแถวซ้ำ | `SELECT DISTINCT city FROM customer;` | [2](02-select.html) |
| คำนวณและตั้งชื่อ | `SELECT name, price * 1.07 AS with_vat FROM product;` | [7](07-expressions.html) |
| ปัดเศษ | `SELECT round(10 / 3.0, 2);` | [7](07-expressions.html) |
| แปลงชนิด | `SELECT CAST('42' AS INTEGER) + 1;` | [7](07-expressions.html) |

### กรองแถว

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| เทียบค่า | `SELECT name FROM product WHERE price > 50;` | [3](03-where.html) |
| และ / หรือ | `SELECT name FROM product WHERE price < 50 AND stock > 0;` | [4](04-and-or-in.html) |
| อยู่ในรายการ | `SELECT name FROM customer WHERE city IN ('Bangkok', 'Phuket');` | [4](04-and-or-in.html) |
| อยู่ในช่วง | `SELECT name FROM product WHERE price BETWEEN 30 AND 60;` | [4](04-and-or-in.html) |
| ขึ้นต้นด้วย | `SELECT name FROM product WHERE name LIKE 'C%';` | [5](05-like-null.html) |
| ไม่มีค่า | `SELECT name FROM customer WHERE phone IS NULL;` | [5](05-like-null.html) |
| ใส่ค่าแทน NULL | `SELECT name, coalesce(phone, '-') FROM customer;` | [5](05-like-null.html) |

### เรียงและตัด

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| เรียงน้อยไปมาก | `SELECT name, price FROM product ORDER BY price;` | [6](06-order-limit.html) |
| เรียงมากไปน้อย | `SELECT name, price FROM product ORDER BY price DESC;` | [6](06-order-limit.html) |
| เรียงหลายคอลัมน์ | `SELECT name, city FROM customer ORDER BY city, name;` | [6](06-order-limit.html) |
| เอาแค่ N แถว | `SELECT name, price FROM product ORDER BY price DESC LIMIT 3;` | [6](06-order-limit.html) |
| ข้ามไปหน้าถัดไป | `SELECT name FROM product ORDER BY id LIMIT 5 OFFSET 5;` | [6](06-order-limit.html) |

### วันที่และเวลา

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| วันนี้ | `SELECT date('now');` | [8](08-dates.html) |
| บวกวัน | `SELECT date('2026-12-01', '+7 days');` | [8](08-dates.html) |
| ปีและเดือน | `SELECT strftime('%Y-%m', ordered) FROM orders;` | [8](08-dates.html) |
| ห่างกันกี่วัน | `SELECT julianday('2026-12-01') - julianday(joined) FROM customer;` | [8](08-dates.html) |
| วันสิ้นเดือน | `SELECT date('2026-02-10', 'start of month', '+1 month', '-1 day');` | [8](08-dates.html) |

## สรุปผลและเชื่อมตาราง

### สรุปผลและจัดกลุ่ม

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| นับ รวม เฉลี่ย | `SELECT count(*), sum(stock), avg(price) FROM product;` | [9](09-aggregates.html) |
| น้อยสุด มากสุด | `SELECT min(price), max(price) FROM product;` | [9](09-aggregates.html) |
| นับค่าไม่ซ้ำ | `SELECT count(DISTINCT city) FROM customer;` | [9](09-aggregates.html) |
| สรุปทีละกลุ่ม | `SELECT city, count(*) FROM customer GROUP BY city;` | [10](10-group-by.html) |
| กรองกลุ่ม | `SELECT city, count(*) FROM customer GROUP BY city HAVING count(*) >= 3;` | [10](10-group-by.html) |
| ต่อค่าในกลุ่ม | `SELECT city, group_concat(name, ', ') FROM customer GROUP BY city;` | [10](10-group-by.html) |

### JOIN

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| แถวที่คู่กัน | `SELECT p.name, c.name FROM product AS p JOIN category AS c ON c.id = p.category_id;` | [11](11-join.html) |
| เก็บแถวฝั่งซ้ายไว้ทุกแถว | `SELECT c.name, o.id FROM customer AS c LEFT JOIN orders AS o ON o.customer_id = c.id;` | [12](12-outer-join.html) |
| ฝั่งซ้ายที่ไม่มีคู่ | `SELECT c.name FROM customer AS c LEFT JOIN orders AS o ON o.customer_id = c.id WHERE o.id IS NULL;` | [12](12-outer-join.html) |

### คิวรีซ้อน เซต และ CASE

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| เทียบกับค่าจากคิวรีซ้อน | `SELECT name FROM product WHERE price > (SELECT avg(price) FROM product);` | [13](13-subqueries.html) |
| อยู่ในผลของคิวรีซ้อน | `SELECT name FROM customer WHERE id IN (SELECT customer_id FROM orders);` | [13](13-subqueries.html) |
| มีแถวที่ตรงไหม | `SELECT name FROM customer AS c WHERE NOT EXISTS (SELECT 1 FROM orders AS o WHERE o.customer_id = c.id);` | [13](13-subqueries.html) |
| รวมผลสองคิวรี | `SELECT name FROM category UNION ALL SELECT name FROM product;` | [14](14-union.html) |
| อยู่ในอันแรกแต่ไม่อยู่ในอันหลัง | `SELECT id FROM customer EXCEPT SELECT customer_id FROM orders;` | [14](14-union.html) |
| อยู่ในทั้งสองอัน | `SELECT customer_id FROM orders WHERE status = 'paid' INTERSECT SELECT customer_id FROM orders WHERE status = 'shipped';` | [14](14-union.html) |
| เลือกค่าตามเงื่อนไข | `SELECT name, CASE WHEN stock = 0 THEN 'sold out' ELSE 'in stock' END FROM product;` | [15](15-case.html) |

## เปลี่ยนข้อมูล

### เพิ่ม แก้ ลบ

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| เพิ่มแถว | `INSERT INTO category (name) VALUES ('Toys');` | [16](16-insert.html) |
| เพิ่มหลายแถว | `INSERT INTO category (name) VALUES ('Fruit'), ('Pet');` | [16](16-insert.html) |
| เพิ่มจากคิวรี | `INSERT INTO category (name) SELECT upper(name) FROM category WHERE id = 1;` | [16](16-insert.html) |
| แก้ค่า | `UPDATE product SET price = price + 5 WHERE id = 11;` | [17](17-update-delete.html) |
| ลบแถว | `DELETE FROM category WHERE name = 'Pet';` | [17](17-update-delete.html) |
| เพิ่ม หรือแก้ถ้ามีแล้ว | `INSERT INTO category (id, name) VALUES (5, 'Toys & Games') ON CONFLICT (id) DO UPDATE SET name = excluded.name;` | [18](18-upsert-returning.html) |
| ดูแถวที่เพิ่งเปลี่ยน | `UPDATE product SET stock = stock + 10 WHERE stock = 0 RETURNING id, name, stock;` | [18](18-upsert-returning.html) |

### transaction

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| เริ่ม | `BEGIN;` | [19](19-transactions.html) |
| บันทึกทั้งหมด | `COMMIT;` | [19](19-transactions.html) |
| ยกเลิกทั้งหมด | `ROLLBACK;` | [19](19-transactions.html) |
| จุดพักกลางทาง | `SAVEPOINT before_price;` | [19](19-transactions.html) |
| ย้อนไปจุดพัก | `ROLLBACK TO before_price;` | [19](19-transactions.html) |

## ออกแบบฐานข้อมูล

### ตารางและกฎของข้อมูล

```sql norun
CREATE TABLE supplier (
  id      INTEGER PRIMARY KEY,                 -- เลขประจำแถว
  name    TEXT NOT NULL UNIQUE,                -- ห้ามว่าง ห้ามซ้ำ
  phone   TEXT,
  rating  INTEGER DEFAULT 3 CHECK (rating BETWEEN 1 AND 5),
  category_id INTEGER REFERENCES category(id)  -- foreign key
);
```

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| สร้างตาราง | `CREATE TABLE supplier (id INTEGER PRIMARY KEY, name TEXT NOT NULL);` | [20](20-create-table.html) |
| ตารางที่ตรวจชนิดเข้ม | `CREATE TABLE note (id INTEGER PRIMARY KEY, body TEXT) STRICT;` | [20](20-create-table.html) |
| กฎของคอลัมน์ | `NOT NULL`, `UNIQUE`, `DEFAULT 0`, `CHECK (price >= 0)` | [21](21-constraints.html) |
| โยงไปตารางอื่น | `category_id INTEGER REFERENCES category(id)` | [22](22-foreign-keys.html) |
| เปิดการตรวจ foreign key | `PRAGMA foreign_keys = ON;` | [22](22-foreign-keys.html) |
| เพิ่มคอลัมน์ | `ALTER TABLE supplier ADD COLUMN phone TEXT;` | [23](23-alter.html) |
| เปลี่ยนชื่อคอลัมน์ | `ALTER TABLE supplier RENAME COLUMN phone TO tel;` | [23](23-alter.html) |
| ลบคอลัมน์ | `ALTER TABLE supplier DROP COLUMN tel;` | [23](23-alter.html) |
| เปลี่ยนชื่อตาราง | `ALTER TABLE supplier RENAME TO vendor;` | [23](23-alter.html) |
| ลบตาราง | `DROP TABLE vendor;` | [20](20-create-table.html) |
| ดูคอลัมน์ของตาราง | `PRAGMA table_info(product);` | [20](20-create-table.html) |

### index และ view

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| สร้าง index | `CREATE INDEX customer_city ON customer(city);` | [25](25-indexes.html) |
| index ห้ามซ้ำ | `CREATE UNIQUE INDEX customer_phone ON customer(phone);` | [25](25-indexes.html) |
| ดู index ของตาราง | `PRAGMA index_list(customer);` | [25](25-indexes.html) |
| ลบ index | `DROP INDEX customer_phone;` | [25](25-indexes.html) |
| สร้าง view | `CREATE VIEW in_stock AS SELECT id, name, stock FROM product WHERE stock > 0;` | [30](30-views.html) |
| ใช้ view | `SELECT * FROM in_stock;` | [30](30-views.html) |
| ลบ view | `DROP VIEW in_stock;` | [30](30-views.html) |

### trigger

trigger คือคำสั่งที่ฐานข้อมูลรันเองเมื่อมีการเปลี่ยนข้อมูล เช่น ตัดสต็อกทุกครั้งที่มีรายการสั่งซื้อใหม่ ([บทที่ 31](31-triggers.html)):

```sql norun
CREATE TRIGGER take_stock AFTER INSERT ON order_item
BEGIN
  UPDATE product SET stock = stock - NEW.qty WHERE id = NEW.product_id;
END;

DROP TRIGGER take_stock;
```

## ขั้นสูง

### WITH และ window function

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| ตั้งชื่อคิวรีย่อย | `WITH cheap AS (SELECT * FROM product WHERE price < 40) SELECT name FROM cheap;` | [26](26-with.html) |
| คิวรีเรียกตัวเอง | `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5) SELECT i FROM n;` | [27](27-recursive.html) |
| ลำดับที่ | `SELECT name, price, row_number() OVER (ORDER BY price DESC, id) AS n FROM product ORDER BY n;` | [28](28-window.html) |
| อันดับในแต่ละกลุ่ม | `SELECT category_id, name, rank() OVER (PARTITION BY category_id ORDER BY price DESC) AS r FROM product ORDER BY category_id, r;` | [28](28-window.html) |
| ค่าของแถวก่อนหน้า | `SELECT id, ordered, lag(ordered) OVER (ORDER BY id) FROM orders;` | [28](28-window.html) |
| ยอดสะสม | `SELECT name, stock, sum(stock) OVER (ORDER BY id ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) FROM product;` | [29](29-window-frames.html) |

### JSON

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| สร้าง JSON | `SELECT json_object('name', name, 'price', price) FROM product;` | [32](32-json.html) |
| อ่านค่าใน JSON | `SELECT json_extract('{"a": {"b": 5}}', '$.a.b');` | [32](32-json.html) |
| อ่านค่าแบบสั้น | `SELECT '{"name": "Coffee"}' ->> '$.name';` | [32](32-json.html) |
| แตก array เป็นแถว | `SELECT value FROM json_each('[10, 20, 30]');` | [32](32-json.html) |
| รวมแถวเป็น array | `SELECT json_group_array(name) FROM category;` | [32](32-json.html) |

### ข้อความ

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| ตัวใหญ่ ตัวเล็ก | `SELECT upper(name), lower(name) FROM category;` | [33](33-text-thai.html) |
| ความยาว | `SELECT name, length(name) FROM product;` | [33](33-text-thai.html) |
| ตัดบางส่วน | `SELECT substr(phone, 1, 3) FROM customer;` | [33](33-text-thai.html) |
| แทนที่ | `SELECT replace(phone, '-', '') FROM customer;` | [33](33-text-thai.html) |
| ตัดช่องว่างหัวท้าย | `SELECT trim('  Coffee  ');` | [33](33-text-thai.html) |
| หาตำแหน่ง | `SELECT name, instr(name, ' ') FROM customer;` | [33](33-text-thai.html) |
| จัดรูปแบบ | `SELECT format('%s costs %.2f baht', name, price) FROM product;` | [33](33-text-thai.html) |

การต่อข้อความใช้ `||`:

```sql
SELECT name || ' (' || city || ')' AS who FROM customer WHERE city = 'Phuket';
```

การเรียงตามพจนานุกรมไทยใช้ `COLLATE THAI` ซึ่งเป็นของ phai-sql เอง (SQLite ไม่มี) สังเกตว่า "ไก่" มาก่อน "ขนม" เพราะเรียงตามพยัญชนะ ก ก่อน ข:

```sql phai
SELECT column1 AS word FROM (VALUES ('ขนม'), ('ไก่'), ('กาแฟ')) ORDER BY word COLLATE THAI;
```

## ใช้งานจริง

| ทำอะไร | ตัวอย่าง | บท |
|---|---|---|
| มีไหม (หยุดที่แถวแรก) | `SELECT EXISTS (SELECT 1 FROM orders WHERE customer_id = 1);` | [34](34-performance.html) |
| เทียบช่วงแทนใช้ฟังก์ชัน | `SELECT id FROM orders WHERE ordered >= '2026-10-01' AND ordered < '2026-11-01';` | [34](34-performance.html) |
| จัดไฟล์ให้แน่น | `VACUUM;` | [34](34-performance.html) |
| พารามิเตอร์ | `SELECT name FROM product WHERE id = ?;` | [35](35-safety.html) |
| สำรองเป็นไฟล์ใหม่ | `VACUUM INTO 'backup.db';` | [35](35-safety.html) |
| ตรวจไฟล์ | `PRAGMA integrity_check;` | [35](35-safety.html) |

> [!TIP]
> phai-sql ยังไม่มี `EXPLAIN QUERY PLAN` ดูแผนการรันของคิวรีได้ใน Phai Database Studio: ปุ่ม *แผนการรัน* ในแท็บ SQL (หรือ <kbd>Ctrl</kbd>+<kbd>L</kbd>) ([บทที่ 34](34-performance.html))

> [!TRY]
> ลองใช้หลายเรื่องรวมกันในคิวรีเดียว:
> 1. แสดงชื่อลูกค้าและจำนวนใบสั่งซื้อของแต่ละคน รวมคนที่ยังไม่เคยสั่งด้วย (ให้เป็น 0) เรียงจากมากไปน้อย แล้วตามชื่อ
> 2. แสดงสินค้า 3 ชิ้นที่ขายได้จำนวนชิ้นมากที่สุด (รวม `qty`) จากใบสั่งซื้อที่ไม่ถูกยกเลิก
> 3. ด้วย `WITH` หายอดขายของแต่ละเดือน ไม่นับใบที่ถูกยกเลิก (`strftime('%Y-%m', ordered)`) แล้วใส่ยอดสะสมด้วย window function

```sql answer
SELECT c.name, count(o.id) AS orders
FROM customer AS c
LEFT JOIN orders AS o ON o.customer_id = c.id
GROUP BY c.id
ORDER BY orders DESC, c.name;

SELECT p.name, sum(oi.qty) AS sold
FROM order_item AS oi
JOIN orders AS o ON o.id = oi.order_id
JOIN product AS p ON p.id = oi.product_id
WHERE o.status <> 'cancelled'
GROUP BY p.id
ORDER BY sold DESC, p.name
LIMIT 3;

WITH monthly AS (
  SELECT strftime('%Y-%m', o.ordered) AS month, sum(oi.qty * oi.price) AS sales
  FROM orders AS o
  JOIN order_item AS oi ON oi.order_id = o.id
  WHERE o.status <> 'cancelled'
  GROUP BY month
)
SELECT month, sales, sum(sales) OVER (ORDER BY month) AS running_total
FROM monthly
ORDER BY month;
```
