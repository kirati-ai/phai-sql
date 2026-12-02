# Window functions: คำนวณข้ามแถวโดยไม่ยุบแถว

:: คำนวณจากกลุ่มของแถวได้แบบ GROUP BY แต่ทุกแถวยังอยู่ครบ ใช้จัดอันดับ เทียบกับค่าเฉลี่ย และหาตัวที่ดีที่สุดของแต่ละกลุ่ม

## GROUP BY ยุบแถว แต่ OVER เก็บแถวไว้

`GROUP BY` ในบทที่ 10 ยุบแถวของแต่ละกลุ่มให้เหลือแถวเดียว ถ้าถามราคาเฉลี่ยของแต่ละหมวด จะได้ 4 แถว หมวดละแถว ส่วนสินค้าแต่ละชิ้นหายไปจากผลลัพธ์:

```sql
SELECT category_id, count(*) AS products, avg(price) AS avg_price
FROM product
GROUP BY category_id;
```

แต่บ่อยครั้งเราอยากได้ทั้งสองอย่างพร้อมกัน คือเห็นสินค้าทีละชิ้น *และ* เห็นตัวเลขที่คำนวณจากหลายแถววางอยู่ข้างๆ เช่น "ราคานี้ห่างจากราคาเฉลี่ยเท่าไร" งานแบบนี้คืองานของ **window function** แค่เติม `OVER (...)` หลังฟังก์ชันอย่าง `avg()` ฟังก์ชันนั้นจะไม่ยุบแถวอีกต่อไป มันคำนวณจาก "หน้าต่าง" (window) ของแถว แล้วเขียนคำตอบลงในทุกแถว

`OVER ()` ที่ข้างในว่าง แปลว่าหน้าต่างคือผลลัพธ์ทั้งหมด:

```sql
SELECT name, price, avg(price) OVER () AS avg_all, price - avg(price) OVER () AS diff
FROM product
ORDER BY id;
```

สินค้าทั้ง 12 ชิ้นยังอยู่ครบ ทุกแถวมีราคาเฉลี่ยของทั้ง 12 ชิ้นคือ 57.5 อยู่ข้างๆ และ `diff` บอกว่าห่างจากค่าเฉลี่ยเท่าไร เช่น Cashew Nuts แพงกว่าค่าเฉลี่ย 92.5 ส่วน Pen ถูกกว่า 42.5

ฟังก์ชันรวมทุกตัวที่รู้จักแล้ว `count`, `sum`, `avg`, `min`, `max` ใช้เป็น window function ได้ทันทีเมื่อมี `OVER`

## PARTITION BY: หน้าต่างแยกตามกลุ่ม

`PARTITION BY` แบ่งแถวเป็นกลุ่มเหมือน `GROUP BY` แต่ยังเก็บทุกแถวไว้ แต่ละแถวจะเห็นเฉพาะแถวในกลุ่มของตัวเอง:

```sql
SELECT name, category_id, price,
       count(*)   OVER (PARTITION BY category_id) AS in_category,
       avg(price) OVER (PARTITION BY category_id) AS category_avg
FROM product
ORDER BY category_id, id;
```

Coffee, Green Tea และ Orange Juice (หมวด 1) ต่างเห็นเครื่องดื่ม 3 ชิ้น ราคาเฉลี่ยประมาณ 46.67 ส่วน Croissant, Banana Bread และ Cheesecake เห็นค่าเฉลี่ยของหมวดเบเกอรี่ประมาณ 71.67 และหมวดอื่นก็เช่นกัน ตัวเลขชุดเดียวกับ `GROUP BY` ข้างบน แต่คราวนี้มาอยู่ข้างสินค้าทุกชิ้น

> [!NOTE]
> `ORDER BY` ท้ายคำสั่งแค่เรียงผลลัพธ์ที่ออกมา ไม่เกี่ยวกับหน้าต่างเลย หน้าต่างกำหนดว่าฟังก์ชันจะเห็นแถวไหนบ้าง ไม่ได้กำหนดว่าผลลัพธ์เรียงแบบไหน

## ORDER BY ใน OVER: ใส่ลำดับและจัดอันดับ

ใส่ `ORDER BY` ไว้ใน `OVER` แถวในหน้าต่างจะเรียงตามนั้น คราวนี้ฟังก์ชันที่นับลำดับแถวก็ใช้ได้แล้ว `row_number()` ให้เลข 1, 2, 3, ... ตามลำดับนั้น:

```sql
SELECT name, price, row_number() OVER (ORDER BY price DESC, name) AS place
FROM product
ORDER BY place;
```

Cashew Nuts แพงที่สุดได้ที่ 1 ส่วน Pen ถูกที่สุดได้ที่ 12

> [!TIP]
> Highlighter กับ Potato Chips ราคาเท่ากันคือ 25 ถ้า `ORDER BY` ใน `OVER` มีแค่ `price DESC` ใครได้อันดับก่อนจะขึ้นกับโชค และวันหนึ่งอาจสลับกันได้ จึงเติม `name` ไว้ตัดสินเมื่อเสมอกัน เวลาใส่ลำดับแถว ให้เรียงด้วยสิ่งที่ไม่มีวันซ้ำกันเสมอ (เติม `id` หรือ `name` ไว้ท้าย)

ถ้าอยากให้ตัวที่เสมอกันได้อันดับเดียวกัน เหมือนการแข่งขัน มีวิธีนับสามแบบ ดูพร้อมกันเลย:

```sql
SELECT name, price,
       row_number() OVER (ORDER BY price, name) AS row_number,
       rank()       OVER (ORDER BY price) AS rank,
       dense_rank() OVER (ORDER BY price) AS dense_rank
FROM product
ORDER BY price, name;
```

- `row_number()` ไม่ซ้ำกันเลย Highlighter ได้ 2 และ Potato Chips ได้ 3 ทั้งที่ราคาเท่ากัน
- `rank()` ให้ตัวที่เสมอกันได้อันดับเดียวกัน แล้วข้ามเลขไป ทั้งสองได้ 2 และ Notebook ที่ตามมาได้ **4** เหมือนวิ่งแข่งที่มีสองคนเข้าที่สองพร้อมกัน ก็จะไม่มีที่สาม
- `dense_rank()` ให้ตัวที่เสมอกันได้อันดับเดียวกัน แต่ไม่ข้ามเลข ทั้งสองได้ 2 และ Notebook ได้ **3** สินค้าชิ้นสุดท้ายได้ `dense_rank` เป็น 11 เพราะราคามีอยู่ 11 แบบ

`ntile(n)` แบ่งแถวออกเป็น `n` กลุ่มตามลำดับ ให้แต่ละกลุ่มเท่ากันที่สุด `ntile(4)` แบ่งสินค้าเป็นสี่ส่วนตามราคา:

```sql
SELECT name, price, ntile(4) OVER (ORDER BY price, name) AS quarter
FROM product
ORDER BY price, name;
```

สินค้า 12 ชิ้นแบ่ง 4 กลุ่ม ได้กลุ่มละ 3 ชิ้น กลุ่ม 1 คือสามชิ้นที่ถูกที่สุด กลุ่ม 4 คือสามชิ้นที่แพงที่สุด

`PARTITION BY` กับ `ORDER BY` ใส่ใน `OVER` เดียวกันได้ เลขลำดับจะเริ่มที่ 1 ใหม่ในทุกกลุ่ม นี่คืออันดับราคาของสินค้าแต่ละชิ้นภายในหมวดของตัวเอง:

```sql
SELECT category_id, name, price,
       row_number() OVER (PARTITION BY category_id ORDER BY price DESC) AS place_in_category
FROM product
ORDER BY category_id, place_in_category;
```

## window function ทำงานหลัง WHERE และ GROUP BY

คำสั่งหนึ่งทำงานตามลำดับนี้ `FROM` แล้ว `WHERE` แล้ว `GROUP BY` กับ `HAVING` จากนั้นจึงคำนวณ window function ใน `SELECT` และ `ORDER BY` เป็นอย่างสุดท้าย เพราะฉะนั้น `WHERE` ใช้ window function ไม่ได้ ตอนที่ `WHERE` ทำงาน หน้าต่างยังไม่ได้คำนวณเลย:

```sql error
SELECT name, price
FROM product
WHERE row_number() OVER (ORDER BY price DESC) <= 3;
```

ทางออกคือ CTE (บทที่ 26) คำนวณเลขลำดับในขั้นหนึ่ง แล้วค่อยเลือกแถวในขั้นถัดไป:

```sql
WITH numbered AS (
  SELECT name, price, row_number() OVER (ORDER BY price DESC, name) AS place
  FROM product
)
SELECT name, price, place FROM numbered
WHERE place <= 3
ORDER BY place;
```

การทำงานหลัง `GROUP BY` ก็มีข้อดี window function จัดอันดับกลุ่มที่ `GROUP BY` เพิ่งสร้างได้ ตัวอย่างนี้จัดอันดับยอดของใบสั่งซื้อแต่ละใบ จากมากไปน้อย:

```sql
SELECT o.id, o.ordered, sum(oi.qty * oi.price) AS total,
       rank() OVER (ORDER BY sum(oi.qty * oi.price) DESC) AS place
FROM orders AS o JOIN order_item AS oi ON oi.order_id = o.id
GROUP BY o.id
ORDER BY place, o.id;
```

ใบที่ 9 ยอดสูงสุด 490 บาท ใบที่ 4 กับ 11 ยอด 300 เท่ากัน ได้ที่ 4 ร่วมกัน ใบถัดไปจึงได้ที่ 6 ใบที่ 3 กับ 12 ได้ที่ 9 ร่วมกันที่ 175 บาท ใบถัดไปได้ที่ 11 `rank()` ทำแบบเดียวกับการแข่งขันจริงทุกอย่าง

## สินค้าขายดีที่สุดของแต่ละหมวด

"ตัวที่ดีที่สุด *หนึ่งตัว* ของแต่ละกลุ่ม" เช่น สินค้าขายดีที่สุดของแต่ละหมวด ใบสั่งซื้อล่าสุดของลูกค้าแต่ละคน เป็นคำถามที่พบบ่อยที่สุดอย่างหนึ่งในงานจริง และ window function ตอบได้สวยมาก เริ่มจากดูว่าสินค้าแต่ละชิ้นขายได้กี่ชิ้น:

```sql
SELECT p.category_id, p.name, sum(oi.qty) AS sold
FROM product AS p JOIN order_item AS oi ON oi.product_id = p.id
GROUP BY p.id
ORDER BY p.category_id, sold DESC;
```

ได้ 11 แถว เพราะ Highlighter ยังขายไม่ได้เลย `JOIN` จึงไม่มีแถวของมัน ทีนี้ทำสามขั้นใน CTE รวมยอดขาย จัดอันดับภายในหมวด แล้วเก็บเฉพาะอันดับ 1:

```sql
WITH sales AS (
  SELECT p.category_id, p.name, sum(oi.qty) AS sold
  FROM product AS p JOIN order_item AS oi ON oi.product_id = p.id
  GROUP BY p.id
),
ranked AS (
  SELECT category_id, name, sold,
         rank() OVER (PARTITION BY category_id ORDER BY sold DESC) AS place
  FROM sales
)
SELECT c.name AS category, r.name AS best_seller, r.sold
FROM ranked AS r JOIN category AS c ON c.id = r.category_id
WHERE r.place = 1
ORDER BY c.id;
```

หมวดเครื่องดื่ม Coffee นำด้วย 7 ชิ้น เบเกอรี่ Croissant 6 ชิ้น ขนม Potato Chips 11 ชิ้น และเครื่องเขียน Pen 35 ชิ้น

> [!TIP]
> เลือกวิธีนับตามที่อยากได้เมื่อมีตัวเสมอกัน `rank()` (หรือ `dense_rank()`) กับ `place = 1` ให้ *ทุก* ตัวที่ได้ที่หนึ่งร่วมกัน หมวดหนึ่งจึงอาจมีสองแถว ส่วน `row_number()` ให้หมวดละแถวพอดี แต่ตัวไหนในบรรดาตัวที่เสมอกันจะได้ไป ขึ้นกับ `ORDER BY` ที่เราเขียน ถ้าอยากได้ "3 อันดับแรกของแต่ละกลุ่ม" ก็ใช้ `place <= 3` แบบเดียวกัน

> [!TRY]
> 1. ให้เลขสมาชิกลูกค้าทุกคน 1, 2, 3, ... ตามลำดับวันที่สมัคร (`joined`)
> 2. แสดงยอดรวมของใบสั่งซื้อแต่ละใบ และอันดับของมันในบรรดาใบทั้งหมด ยอดมากได้อันดับต้น ใบที่ยอดเท่ากันได้อันดับเดียวกัน
> 3. แสดงสินค้าสองชิ้นที่ถูกที่สุดของแต่ละหมวด (ถ้าราคาเท่ากัน ให้ชื่อตัดสิน)

```sql answer
SELECT name, joined, row_number() OVER (ORDER BY joined, id) AS member_no
FROM customer
ORDER BY member_no;

SELECT o.id, sum(oi.qty * oi.price) AS total,
       rank() OVER (ORDER BY sum(oi.qty * oi.price) DESC) AS place
FROM orders AS o JOIN order_item AS oi ON oi.order_id = o.id
GROUP BY o.id
ORDER BY place, o.id;

WITH ranked AS (
  SELECT category_id, name, price,
         row_number() OVER (PARTITION BY category_id ORDER BY price, name) AS place
  FROM product
)
SELECT category_id, name, price FROM ranked
WHERE place <= 2
ORDER BY category_id, place;
```
