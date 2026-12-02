# View: ตั้งชื่อให้คำสั่ง SELECT

:: เก็บคำสั่งที่ใช้บ่อยไว้ในฐานข้อมูลพร้อมชื่อ แล้วใช้มันเหมือนเป็นตารางหนึ่ง

## view คืออะไร

ถึงตอนนี้คำสั่งของเราบางอันเริ่มยาวแล้ว แค่ยอดรวมของใบสั่งซื้อก็ต้อง JOIN `orders`, `customer` และ `order_item` แล้วรวมยอด ถ้าต้องพิมพ์ทั้งหมดทุกครั้งก็เหนื่อยและพิมพ์ผิดง่าย

**view** คือคำสั่ง `SELECT` ที่เก็บไว้ในฐานข้อมูลพร้อมชื่อ สร้างแล้วอ่านจากมันได้เหมือนอ่านจากตาราง สร้างด้วย `CREATE VIEW ชื่อ AS SELECT ...`:

```sql
CREATE VIEW order_total AS
SELECT o.id, c.name AS customer, o.ordered, o.status,
       sum(oi.qty * oi.price) AS total
FROM orders AS o
JOIN customer AS c ON c.id = o.customer_id
JOIN order_item AS oi ON oi.order_id = o.id
GROUP BY o.id;
```

ไม่มีผลลัพธ์ออกมา คำสั่งนี้แค่เก็บคำสั่ง SELECT ไว้ ทีนี้ลองอ่าน view ดู:

```sql
SELECT * FROM order_total ORDER BY id;
```

ได้ใบสั่งซื้อครบ 15 ใบ แต่ละใบมีชื่อลูกค้าและยอดรวม จากคำสั่งที่สั้นพอๆ กับ `SELECT * FROM category`

## ใช้ view เหมือนตาราง

ที่ไหนใน `SELECT` ที่ใส่ชื่อตารางได้ ก็ใส่ชื่อ view ได้ ใช้กับ `WHERE`, `GROUP BY`, `JOIN`, subquery ได้หมด ตัวอย่างนี้หายอดซื้อของลูกค้าแต่ละคน ไม่นับใบที่ยกเลิก:

```sql
SELECT customer, count(*) AS orders, sum(total) AS spent
FROM order_total
WHERE status <> 'cancelled'
GROUP BY customer
ORDER BY spent DESC, customer;
```

Wichai Saelim นำด้วย 865 บาทจาก 2 ใบ Malee Srisuk กับ Somchai Jaidee ซื้อ 400 บาทเท่ากัน `customer` ที่ต่อท้าย `spent DESC` จึงเป็นตัวตัดสินลำดับ

ชื่อคอลัมน์ของ view มาจาก `SELECT` ข้างใน `customer` และ `total` มาจาก `AS` ในนั้น คอลัมน์ที่คำนวณขึ้นใน view ควรตั้งชื่อด้วย `AS` ทุกตัว ไม่อย่างนั้นวันหลังจะต้องเรียกชื่อแบบ `sum(oi.qty * oi.price)`

## view เก็บคำสั่ง ไม่ได้เก็บข้อมูล

นี่คือเรื่องสำคัญที่สุดของ view คือ view **ไม่มีข้อมูลของตัวเอง** มันเก็บไว้แค่คำสั่ง แล้วรันคำสั่งนั้นใหม่ทุกครั้งที่เราอ่าน อะไรเปลี่ยนในตาราง view ก็เห็นทันที

ตอนนี้ใบสั่งซื้อที่ 13 มียอด 90 บาท:

```sql
SELECT * FROM order_total WHERE id = 13;
```

เพิ่มชาเขียว 3 ขวดลงในใบนี้ ในตาราง `order_item` แล้วอ่าน view อีกครั้ง โดยไม่แตะ view เลย:

```sql
INSERT INTO order_item (order_id, product_id, qty, price) VALUES (13, 2, 3, 45);
SELECT * FROM order_total WHERE id = 13;
```

ยอดกลายเป็น 225 คือ 90 + 3 × 45 view ไม่มีวัน "ล้าสมัย" เพราะมันไม่มีอะไรของตัวเองให้ล้าสมัย

> [!WARN]
> view ไม่ได้ทำให้คำสั่งเร็วขึ้น อ่าน `order_total` ครั้งหนึ่ง ฐานข้อมูลก็ต้อง JOIN และ `sum` ใหม่ทั้งหมดทุกครั้ง เหมือนเราพิมพ์คำสั่งเต็มเอง view ช่วยประหยัดแรง *เรา* ไม่ได้ประหยัดแรงฐานข้อมูล ถ้า view ช้า ต้องแก้ที่คำสั่งข้างใน และ index ของตารางที่มันใช้ (บทที่ 25)

## view ช่วยซ่อนความซับซ้อน และแสดงแค่บางคอลัมน์

เหตุผลที่ใช้ view บ่อยมีสองอย่าง

**แสดงแค่บางคอลัมน์** เบอร์โทรของลูกค้าเป็นข้อมูลส่วนตัว คนที่ต้องการแค่ชื่อกับเมือง ให้ใช้ view ที่ไม่มีคอลัมน์ `phone` ก็ทำงานได้โดยไม่เห็นเบอร์:

```sql
CREATE VIEW customer_public AS
SELECT id, name, city FROM customer;

SELECT * FROM customer_public WHERE city = 'Bangkok' ORDER BY id;
```

**ซ่อนความซับซ้อน** view เก็บ JOIN, `CASE` และการคำนวณไว้ข้างในได้ คนที่ใช้ก็เห็นแค่คอลัมน์ธรรมดา และตั้งชื่อคอลัมน์ของ view ในวงเล็บหลังชื่อ view ก็ได้ แทนการใส่ `AS` ทีละตัว:

```sql
CREATE VIEW product_list (product, category, price, stock_note) AS
SELECT p.name, c.name, p.price,
       CASE WHEN p.stock = 0 THEN 'out of stock'
            WHEN p.stock < 20 THEN 'running low'
            ELSE 'ok' END
FROM product AS p JOIN category AS c ON c.id = p.category_id;

SELECT * FROM product_list WHERE stock_note <> 'ok' ORDER BY product;
```

มีสินค้า 4 ชิ้นที่ต้องดูแล หมดสองชิ้น ใกล้หมดสองชิ้น คนอ่าน `product_list` ไม่ต้องรู้ว่า `stock_note` มาจากไหน และถ้าวันหนึ่งร้านเปลี่ยน "ใกล้หมด" เป็นน้อยกว่า 10 ก็แก้แค่ view ไม่ต้องแก้ทุกคำสั่งที่ใช้มัน

view เก็บอยู่ในรายการของในฐานข้อมูลคู่กับตาราง คือ `sqlite_schema` โดยมี `type` เป็น `view`:

```sql
SELECT type, name FROM sqlite_schema WHERE type = 'view' ORDER BY name;
```

## แก้ข้อมูลผ่าน view ตรงๆ ไม่ได้

view เป็นแค่คำสั่ง ถ้าเพิ่มแถวเข้าไป แถวนั้นจะไปอยู่ที่ไหน ฐานข้อมูลไม่เดา `INSERT`, `UPDATE` และ `DELETE` กับ view จึงถูกปฏิเสธ:

```sql error
UPDATE customer_public SET city = 'Phuket' WHERE id = 3;
```

```sql error
INSERT INTO customer_public (id, name, city) VALUES (11, 'Dao', 'Trang');
```

ให้แก้ที่ตารางข้างใต้ (`customer`) แทน แล้ว view ก็จะเห็นเอง ถ้าอยากให้คนแก้ข้อมูลผ่าน view ได้จริงๆ เราบอกฐานข้อมูลได้ว่าต้องทำอะไร ด้วย **INSTEAD OF trigger** ซึ่งอยู่ในบทที่ 31

## view ชั่วคราว และ DROP VIEW

`CREATE TEMP VIEW` สร้าง view ที่อยู่แค่ตอนที่การเชื่อมต่อ (connection) นี้ยังเปิดอยู่ เหมาะกับคำสั่งที่ใช้บ่อยระหว่างทำงานชิ้นหนึ่ง โดยไม่ต้องทิ้งไว้ในไฟล์ให้ทุกคนเห็น และ view ยังสร้างจาก view อื่นได้ด้วย:

```sql
CREATE TEMP VIEW big_order AS
SELECT * FROM order_total WHERE total >= 300;

SELECT id, customer, total FROM big_order ORDER BY total DESC;
```

`DROP VIEW` ลบ view ทิ้ง มันลบแค่คำสั่งที่เก็บไว้ ตารางและข้อมูลยังอยู่ครบ:

```sql
DROP VIEW customer_public;
```

```sql error
SELECT * FROM customer_public;
```

`DROP VIEW IF EXISTS` ไม่บ่นถ้าไม่มี view ชื่อนั้น เหมาะกับสคริปต์ที่อาจรันซ้ำ และลูกค้ายังอยู่ครบ:

```sql
DROP VIEW IF EXISTS customer_public;
SELECT count(*) FROM customer;
```

> [!TIP]
> SQLite ไม่มี `ALTER VIEW` ถ้าจะแก้ view ให้ `DROP VIEW` แล้ว `CREATE VIEW` ใหม่ด้วยคำสั่งใหม่ (ทำใน transaction บทที่ 19 จะได้ไม่มีใครเจอช่วงที่ view หายไป)

> [!TRY]
> 1. สร้าง view `out_of_stock` ของสินค้าที่ `stock` เป็น 0 (`id`, `name`, `price`) แล้วอ่านดู
> 2. สร้าง view `category_sales` ที่มีชื่อหมวดและยอดขายของหมวด (`qty * price` ของทุกรายการในใบสั่งซื้อ) แล้วแสดงจากมากไปน้อย
> 3. Orange Juice (id 3) เข้ามาใหม่ 50 ขวด แก้ stock ของมัน แล้วอ่าน `out_of_stock` อีกครั้ง อะไรเปลี่ยนไป และทำไมไม่ต้องแก้ view

```sql answer
CREATE VIEW out_of_stock AS
SELECT id, name, price FROM product WHERE stock = 0;
SELECT * FROM out_of_stock ORDER BY id;

CREATE VIEW category_sales AS
SELECT c.name AS category, sum(oi.qty * oi.price) AS sales
FROM category AS c
JOIN product AS p ON p.category_id = c.id
JOIN order_item AS oi ON oi.product_id = p.id
GROUP BY c.id;
SELECT * FROM category_sales ORDER BY sales DESC;

UPDATE product SET stock = 50 WHERE id = 3;
SELECT * FROM out_of_stock ORDER BY id;
```
