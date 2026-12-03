# CASE: เลือกค่าตามเงื่อนไข

:: ถ้าเป็นแบบนี้ให้ได้ค่านี้ ถ้าเป็นแบบนั้นให้ได้ค่านั้น ใช้ได้ใน SELECT, ORDER BY และในฟังก์ชันสรุปผล

## CASE WHEN: ถ้า...ให้...

หลายครั้งเราอยากได้ค่าที่ขึ้นกับเงื่อนไข เช่น แบ่งสินค้าเป็นกลุ่มราคา ถูก กลาง แพง `CASE` ทำแบบนั้นได้ในคำสั่งเดียว:

```sql
SELECT name, price,
       CASE
         WHEN price < 30  THEN 'cheap'
         WHEN price < 100 THEN 'medium'
         ELSE 'expensive'
       END AS price_band
FROM product
ORDER BY price, id;
```

ฐานข้อมูลอ่าน `WHEN` ทีละข้อจากบนลงล่าง ข้อไหนเป็นจริง **ข้อแรก** ได้ค่าหลัง `THEN` ของข้อนั้นแล้วหยุด ถ้าไม่มีข้อไหนจริงเลยได้ค่าหลัง `ELSE` จบด้วย `END` เสมอ

ลำดับของ `WHEN` จึงสำคัญ `Pen` ราคา 15 บาท ตรงทั้ง `price < 30` และ `price < 100` แต่ได้ `cheap` เพราะข้อแรกจริงก่อน

ถ้าไม่ใส่ `ELSE` แถวที่ไม่ตรงข้อไหนเลยจะได้ `NULL`:

```sql
SELECT name, stock,
       CASE
         WHEN stock = 0 THEN 'out of stock'
         WHEN stock < 20 THEN 'low'
       END AS warning
FROM product
ORDER BY stock, id;
```

สินค้า 2 ชิ้นหมด 2 ชิ้นเหลือน้อย ที่เหลือได้ `NULL` คือไม่มีอะไรต้องเตือน

## CASE x WHEN: เทียบค่าเดียว

ถ้าทุกเงื่อนไขเทียบคอลัมน์เดียวกับค่าต่างๆ เขียนแบบสั้นได้ ใส่คอลัมน์ไว้หลัง `CASE` แล้วหลัง `WHEN` ใส่แค่ค่า:

```sql
SELECT id, status,
       CASE status
         WHEN 'paid'      THEN 'pack it'
         WHEN 'shipped'   THEN 'done'
         WHEN 'cancelled' THEN 'refund?'
       END AS todo
FROM orders
WHERE id <= 6;
```

`CASE status WHEN 'paid'` เหมือน `CASE WHEN status = 'paid'` แบบสั้นใช้ได้แค่การเทียบ "เท่ากับ" อยากใช้ `<`, `LIKE`, `IS NULL` หรือหลายคอลัมน์ ต้องใช้แบบเต็ม

> [!WARN]
> `CASE phone WHEN NULL THEN ...` ไม่มีวันเป็นจริง เพราะแบบสั้นเทียบด้วย `=` และ `NULL = NULL` ได้ `NULL` ไม่ใช่จริง (บทที่ 5) เช็ก `NULL` ต้องใช้แบบเต็ม `CASE WHEN phone IS NULL THEN ...`

## CASE ใน ORDER BY: เรียงตามลำดับที่เรากำหนด

เรียงสถานะตามตัวอักษรจะได้ `cancelled`, `paid`, `shipped` ซึ่งไม่ตรงกับลำดับงาน ร้านอยากเห็นใบที่ต้องแพ็ก (`paid`) ก่อน ตามด้วยใบที่ส่งแล้ว ใบที่ยกเลิกไว้ท้าย ใช้ `CASE` แปลงสถานะเป็นเลขลำดับ แล้วเรียงตามเลขนั้น:

```sql
SELECT id, ordered, status
FROM orders
ORDER BY CASE status
           WHEN 'paid'    THEN 1
           WHEN 'shipped' THEN 2
           ELSE 3
         END,
         ordered;
```

ใบ `paid` 8 ใบขึ้นก่อน (เรียงตามวันที่ภายในกลุ่ม) ตามด้วย `shipped` 5 ใบ และ `cancelled` 2 ใบท้ายสุด เลขลำดับไม่ต้องแสดงในผลลัพธ์ก็ได้

## CASE ในฟังก์ชันสรุปผล: นับตามเงื่อนไขในแถวเดียว

บทที่ 10 นับใบสั่งซื้อแต่ละสถานะได้ด้วย `GROUP BY status` แต่ผลออกมาสถานะละแถว ถ้าอยากเห็นทุกสถานะเป็น *คอลัมน์* ในแถวเดียว ใส่ `CASE` ไว้ในฟังก์ชันสรุปผล:

```sql
SELECT count(*) AS all_orders,
       sum(CASE WHEN status = 'paid'      THEN 1 ELSE 0 END) AS paid,
       sum(CASE WHEN status = 'shipped'   THEN 1 ELSE 0 END) AS shipped,
       sum(CASE WHEN status = 'cancelled' THEN 1 ELSE 0 END) AS cancelled
FROM orders;
```

แต่ละแถวให้ 1 ถ้าตรงสถานะ ให้ 0 ถ้าไม่ตรง รวมกันจึงได้จำนวนแถวที่ตรง 15 ใบ แยกเป็น 8, 5 และ 2

ใช้คู่กับ `GROUP BY` จะได้ตารางสรุปแบบตารางไขว้ เช่น แต่ละเดือน แยกจำนวนใบตามสถานะ และยอดขายเฉพาะใบที่ไม่ยกเลิก:

```sql
SELECT strftime('%Y-%m', o.ordered) AS month,
       count(DISTINCT CASE WHEN o.status = 'paid'    THEN o.id END) AS paid,
       count(DISTINCT CASE WHEN o.status = 'shipped' THEN o.id END) AS shipped,
       sum(CASE WHEN o.status <> 'cancelled' THEN i.qty * i.price ELSE 0 END) AS sales
FROM orders o
JOIN order_item i ON i.order_id = o.id
GROUP BY month;
```

`CASE` ที่ไม่มี `ELSE` ได้ `NULL` สำหรับแถวที่ไม่ตรง และ `count` ไม่นับ `NULL` จึงนับได้เฉพาะใบที่ตรงสถานะ (`DISTINCT` เพราะหนึ่งใบมีหลายบรรทัด) ยอดขายตรงกับที่คิดในบทที่ 10: 820, 1,450 และ 940 บาท

> [!TIP]
> ใน SQLite และ Phai SQL เงื่อนไขมีค่าเป็น 1 (จริง) หรือ 0 (เท็จ) จึงเขียนสั้นๆ ว่า `sum(status = 'paid')` ได้ผลเหมือน `sum(CASE WHEN status = 'paid' THEN 1 ELSE 0 END)` แต่แบบ `CASE` ใช้ได้กับฐานข้อมูลทุกตัว

## coalesce, nullif และ iif

สามฟังก์ชันนี้คือ `CASE` แบบย่อที่ใช้บ่อยจนมีชื่อของตัวเอง

**`coalesce(a, b, ...)`** ได้ค่าแรกที่ไม่ใช่ `NULL` ใช้แทนค่าว่างด้วยค่าที่อ่านรู้เรื่อง:

```sql
SELECT name, coalesce(phone, '(no phone)') AS phone
FROM customer
WHERE city IN ('Bangkok', 'Phuket');
```

`Anan Wongsa` กับ `Siriporn Kaewdee` ไม่มีเบอร์ จึงได้ `(no phone)` แทน `NULL` เท่ากับเขียนว่า `CASE WHEN phone IS NOT NULL THEN phone ELSE '(no phone)' END`

**`nullif(a, b)`** กลับกัน ได้ `NULL` ถ้า `a` เท่ากับ `b` ไม่งั้นได้ `a` ใช้บ่อยที่สุดเพื่อ **กันการหารด้วยศูนย์** เช่น ขายไปแล้วกี่เท่าของของที่เหลือในคลัง สินค้าที่หมดคลังมี `stock` เป็น 0:

```sql
SELECT p.name, p.stock,
       coalesce(sum(i.qty), 0) AS sold,
       round(1.0 * coalesce(sum(i.qty), 0) / nullif(p.stock, 0), 2) AS sold_per_stock
FROM product p
LEFT JOIN order_item i ON i.product_id = p.id
GROUP BY p.id, p.name, p.stock
ORDER BY p.id;
```

`nullif(p.stock, 0)` เปลี่ยน 0 เป็น `NULL` หารด้วย `NULL` ได้ `NULL` แทนที่จะพัง `Orange Juice` กับ `Highlighter` จึงได้ `NULL` (แปลว่า "คิดไม่ได้") ส่วน `coalesce(sum(i.qty), 0)` ทำให้ `Highlighter` ที่ไม่เคยขายได้ 0 แทน `NULL` (ตามที่บอกไว้ในบทที่ 9) และ `1.0 *` ทำให้หารได้ทศนิยม

> [!NOTE]
> SQLite กับ Phai SQL หารด้วยศูนย์ได้ `NULL` อยู่แล้ว ไม่มี error แต่ฐานข้อมูลอื่นหลายตัวจะหยุดด้วย error "division by zero" ใส่ `nullif` ไว้ให้เป็นนิสัย คำสั่งจะใช้ได้ทุกที่ และคนอ่านเห็นชัดว่าเราคิดเรื่องศูนย์ไว้แล้ว

**`iif(เงื่อนไข, ค่าถ้าจริง, ค่าถ้าไม่จริง)`** คือ `CASE WHEN ... THEN ... ELSE ... END` ที่มีเงื่อนไขเดียว เขียนสั้นกว่า:

```sql
SELECT name, stock, iif(stock > 0, 'in stock', 'sold out') AS shelf
FROM product
WHERE category_id = 1;
```

`iif` มีใน SQLite (ตั้งแต่ 3.32) และ Phai SQL ส่วน SQL Server ก็มีชื่อเดียวกัน ฐานข้อมูลอื่นบางตัวไม่มี ถ้าต้องย้ายไปที่อื่น ใช้ `CASE`

> [!TRY]
> 1. แสดงชื่อลูกค้าทุกคน กับคำว่า `'has phone'` หรือ `'no phone'` (ใช้ `CASE` หรือ `iif`)
> 2. ลูกค้าแต่ละคน (`customer_id`) มีใบสั่งซื้อที่จ่ายแล้วกี่ใบ และยกเลิกกี่ใบ ในแถวเดียวกัน
> 3. แสดงสินค้าทั้งหมด ให้ชิ้นที่หมดคลัง (`stock = 0`) ขึ้นก่อน ที่เหลือเรียงตามชื่อ

```sql answer
SELECT name, iif(phone IS NULL, 'no phone', 'has phone') AS phone FROM customer;
SELECT customer_id, sum(CASE WHEN status = 'paid' THEN 1 ELSE 0 END) AS paid, sum(CASE WHEN status = 'cancelled' THEN 1 ELSE 0 END) AS cancelled FROM orders GROUP BY customer_id;
SELECT name, stock FROM product ORDER BY CASE WHEN stock = 0 THEN 0 ELSE 1 END, name;
```
