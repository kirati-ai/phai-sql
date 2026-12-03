# GROUP BY: สรุปผลทีละกลุ่ม

:: แบ่งแถวเป็นกลุ่มแล้วสรุปแต่ละกลุ่ม ลูกค้าแต่ละเมือง ยอดขายแต่ละสินค้า แต่ละเดือน

## แบ่งกลุ่มด้วย GROUP BY

บทที่แล้ว `count(*)` นับลูกค้าได้ 10 คน แต่ถ้าอยากรู้ว่า *แต่ละเมือง* มีกี่คน ต้องบอกฐานข้อมูลให้แบ่งแถวเป็นกลุ่มตามเมืองก่อน แล้วค่อยนับในแต่ละกลุ่ม นั่นคือหน้าที่ของ `GROUP BY`:

```sql
SELECT city, count(*) AS customers
FROM customer
GROUP BY city;
```

ฐานข้อมูลเอาแถวที่ `city` เหมือนกันมารวมเป็นกลุ่มเดียว แต่ละกลุ่มออกมาเป็นหนึ่งแถว ลูกค้า 10 คนจึงกลายเป็น 4 แถว: `Bangkok` 4 คน ส่วน `Chiang Mai`, `Khon Kaen` และ `Phuket` เมืองละ 2 คน

คราวนี้ `city` อยู่ข้างๆ `count(*)` ได้อย่างมีความหมาย เพราะในกลุ่มเดียวกัน `city` มีค่าเดียว

ใบสั่งซื้อแต่ละสถานะ:

```sql
SELECT status, count(*) AS orders
FROM orders
GROUP BY status;
```

จ่ายแล้ว (`paid`) 8 ใบ ส่งแล้ว (`shipped`) 5 ใบ ยกเลิก (`cancelled`) 2 ใบ รวม 15 ใบพอดี

## สรุปหลายอย่างในแต่ละกลุ่ม

ฟังก์ชันสรุปผลทุกตัวจากบทที่ 9 ใช้กับกลุ่มได้ และใส่หลายตัวพร้อมกันได้ เช่น สินค้าแต่ละหมวด:

```sql
SELECT category_id, count(*) AS products, min(price), max(price), sum(stock) AS in_stock
FROM product
GROUP BY category_id;
```

ทุกหมวดมีสินค้า 3 ชิ้น หมวด 3 (ขนม) ราคาห่างกันมากที่สุด จาก 25 ถึง 150 บาท

ยอดขายแต่ละสินค้า จากตาราง `order_item` แล้วเรียงจากขายได้มากไปน้อยด้วย `ORDER BY` (ซึ่งมาหลัง `GROUP BY`):

```sql
SELECT product_id, sum(qty) AS sold, sum(qty * price) AS sales
FROM order_item
GROUP BY product_id
ORDER BY sales DESC, product_id;
```

สินค้าเลข 10 (`Notebook`) ทำเงินมากที่สุด 540 บาท แต่สินค้าเลข 11 (`Pen`) ขายได้จำนวนชิ้นมากที่สุด 35 ชิ้น ส่วนสินค้าเลข 12 ไม่โผล่มาเลย เพราะไม่เคยขายได้ ไม่มีแถวใน `order_item` ให้จัดกลุ่ม

> [!TIP]
> สินค้าเลข 6 กับเลข 8 ขายได้ 360 บาทเท่ากัน เราจึงใส่ `product_id` ต่อท้าย `ORDER BY` ไว้ ให้ลำดับแน่นอนทุกครั้ง ถ้าไม่ใส่ แถวที่ค่าเท่ากันจะออกมาลำดับไหนก็ได้

## จัดกลุ่มด้วยหลายคอลัมน์ หรือด้วยนิพจน์

`GROUP BY` ใส่ได้หลายคอลัมน์ แถวจะอยู่กลุ่มเดียวกันเมื่อ *ทุก* คอลัมน์ตรงกัน เช่น ลูกค้าแต่ละคนมีใบสั่งซื้อสถานะไหนกี่ใบ:

```sql
SELECT customer_id, status, count(*) AS orders
FROM orders
GROUP BY customer_id, status;
```

ลูกค้าเลข 1 มีสองแถว: จ่ายแล้ว 2 ใบ กับส่งแล้ว 1 ใบ ได้ 13 กลุ่มจากใบสั่งซื้อ 15 ใบ

จัดกลุ่มด้วยนิพจน์ก็ได้ เช่น แยกตามเดือน โดยตัดวันที่ด้วย `strftime('%Y-%m', ...)` จากบทที่ 8:

```sql
SELECT strftime('%Y-%m', ordered) AS month, count(*) AS orders
FROM orders
GROUP BY month;
```

กันยายน 4 ใบ ตุลาคม 6 ใบ พฤศจิกายน 5 ใบ สังเกตว่า `GROUP BY month` ใช้ชื่อที่ตั้งด้วย `AS` ได้ SQLite และ Phai SQL ยอมให้ทำแบบนี้ ถ้าจะย้ายไปฐานข้อมูลอื่น ให้เขียนนิพจน์เต็มซ้ำใน `GROUP BY` แทน

## ยอดขายต่อเดือนและต่อหมวด

ยอดขายต่อเดือนต้องใช้สองตาราง วันที่อยู่ใน `orders` แต่จำนวนกับราคาอยู่ใน `order_item` การต่อสองตารางเข้าด้วยกันคือ `JOIN` ซึ่งบทที่ 11 จะอธิบายทีละขั้น ตอนนี้ดูแค่ว่า `GROUP BY` ทำงานกับผลของ `JOIN` ได้เหมือนตารางเดียว:

```sql
SELECT strftime('%Y-%m', o.ordered) AS month, sum(i.qty * i.price) AS sales
FROM orders AS o
JOIN order_item AS i ON i.order_id = o.id
WHERE o.status <> 'cancelled'
GROUP BY month;
```

ไม่นับใบที่ยกเลิก กันยายนขายได้ 820 บาท ตุลาคม 1,450 บาท พฤศจิกายน 940 บาท

ยอดขายต่อหมวด ใช้ชื่อหมวดจากตาราง `category`:

```sql
SELECT c.name AS category, sum(i.qty * i.price) AS sales
FROM order_item AS i
JOIN product AS p ON p.id = i.product_id
JOIN category AS c ON c.id = p.category_id
GROUP BY c.name
ORDER BY sales DESC;
```

เครื่องเขียน (`Stationery`) ขายได้มากที่สุด 1,065 บาท เครื่องดื่ม (`Drinks`) น้อยที่สุด 690 บาท (ตัวอย่างนี้ไม่ได้กรองใบที่ยกเลิกออก)

## HAVING: กรองกลุ่ม

`WHERE` กรอง **แถว** ก่อนจัดกลุ่ม ส่วน `HAVING` กรอง **กลุ่ม** หลังสรุปผลแล้ว จึงใช้ฟังก์ชันสรุปผลได้ เช่น ใบสั่งซื้อที่ยอดรวมตั้งแต่ 300 บาทขึ้นไป:

```sql
SELECT order_id, sum(qty * price) AS total
FROM order_item
GROUP BY order_id
HAVING sum(qty * price) >= 300;
```

ได้ 5 ใบ ใบที่ 9 สูงสุด 490 บาท

ใช้ทั้งสองอย่างในคำสั่งเดียวได้ เช่น ลูกค้าที่สั่งซื้อ (ไม่นับที่ยกเลิก) ตั้งแต่ 2 ครั้งขึ้นไป:

```sql
SELECT customer_id, count(*) AS orders
FROM orders
WHERE status <> 'cancelled'
GROUP BY customer_id
HAVING count(*) >= 2;
```

`WHERE` ทิ้งใบที่ยกเลิกไปก่อน (2 ใบ) แล้วจึงจัดกลุ่มนับ สุดท้าย `HAVING` เก็บเฉพาะกลุ่มที่นับได้ 2 ขึ้นไป ได้ลูกค้า 4 คน ลูกค้าเลข 3 กับ 4 หลุดไป เพราะอีกใบของเขาถูกยกเลิก

> [!WARN]
> เงื่อนไขที่ไม่เกี่ยวกับค่าสรุป ใส่ `WHERE` ดีกว่าใส่ `HAVING` ผลเหมือนกัน แต่ `WHERE` ทิ้งแถวตั้งแต่ต้น ฐานข้อมูลทำงานน้อยกว่า และอ่านแล้วเข้าใจง่ายกว่า ส่วนเงื่อนไขที่มี `count`, `sum` ฯลฯ ต้องอยู่ใน `HAVING` เท่านั้น

## ลำดับที่เขียน กับลำดับที่ทำงาน

ส่วนต่างๆ ของ `SELECT` ต้องเขียนตามลำดับนี้เสมอ แต่ฐานข้อมูลคิดผลตามอีกลำดับหนึ่ง:

| เขียน | ทำงาน | ทำอะไร |
|---|---|---|
| 1. `SELECT` | 5 | เลือกคอลัมน์ คำนวณนิพจน์ ตั้งชื่อ |
| 2. `FROM` | 1 | อ่านตาราง (และ `JOIN`) |
| 3. `WHERE` | 2 | กรองแถว |
| 4. `GROUP BY` | 3 | จัดกลุ่ม สรุปผล |
| 5. `HAVING` | 4 | กรองกลุ่ม |
| 6. `ORDER BY` | 6 | เรียงผล |
| 7. `LIMIT` | 7 | ตัดเอาแค่บางแถว |

ลำดับที่ทำงานอธิบายได้หลายเรื่อง: `WHERE` ใช้ `count(*)` ไม่ได้เพราะตอนนั้นยังไม่จัดกลุ่ม `ORDER BY` ใช้ชื่อที่ตั้งใน `SELECT` ได้เพราะทำงานทีหลัง และ `LIMIT` ตัดหลังเรียงแล้ว จึงได้ "อันดับต้นๆ" ที่ถูกต้อง เช่น 3 สินค้าขายดีที่สุด:

```sql
SELECT product_id, sum(qty * price) AS sales
FROM order_item
GROUP BY product_id
ORDER BY sales DESC
LIMIT 3;
```

## คอลัมน์ลอยในคำสั่งที่จัดกลุ่ม

กฎของ SQL มาตรฐาน: ในคำสั่งที่มี `GROUP BY` ทุกคอลัมน์ใน `SELECT` ต้องเป็นคอลัมน์ที่จัดกลุ่ม หรืออยู่ในฟังก์ชันสรุปผล SQLite กับ Phai SQL ไม่บังคับกฎนี้:

```sql
SELECT customer_id, ordered, count(*) AS orders
FROM orders
GROUP BY customer_id;
```

ลูกค้าเลข 1 สั่ง 3 ครั้ง (2, 12 กันยายน และ 28 ตุลาคม) แต่ `ordered` แสดงแค่ `2026-09-02` วันเดียว เป็นค่าจากแถวใดแถวหนึ่งในกลุ่ม ไม่ใช่วันแรกหรือวันล่าสุดที่ตั้งใจเลือก

> [!WARN]
> อย่าพึ่งคอลัมน์ลอย (bare column) แบบนี้ มันไม่ผิด error จึงไม่เตือน แต่ค่าที่ได้ไม่มีความหมาย และฐานข้อมูลอื่นจะปฏิเสธคำสั่ง ถ้าอยากได้วันสั่งล่าสุด เขียนให้ชัดว่า `max(ordered)`

```sql
SELECT customer_id, min(ordered) AS first_order, max(ordered) AS last_order, count(*) AS orders
FROM orders
GROUP BY customer_id;
```

> [!TRY]
> 1. นับสินค้าแต่ละหมวด (`category_id`) เฉพาะที่ยังมีของ (`stock > 0`)
> 2. ใบสั่งซื้อแต่ละใบมีของรวมกี่ชิ้น (`sum(qty)`) เรียงจากมากไปน้อย ถ้าเท่ากันเรียงตามเลขใบ
> 3. เมืองไหนมีลูกค้ามากกว่า 2 คน
> 4. ยอดขายแต่ละสินค้า (`product_id`) เฉพาะที่ขายได้รวมตั้งแต่ 300 บาทขึ้นไป

```sql answer
SELECT category_id, count(*) FROM product WHERE stock > 0 GROUP BY category_id;
SELECT order_id, sum(qty) AS items FROM order_item GROUP BY order_id ORDER BY items DESC, order_id;
SELECT city, count(*) FROM customer GROUP BY city HAVING count(*) > 2;
SELECT product_id, sum(qty * price) AS sales FROM order_item GROUP BY product_id HAVING sales >= 300;
```
