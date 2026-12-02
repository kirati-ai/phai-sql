# กรอบของหน้าต่าง: ยอดสะสม ค่าเฉลี่ยเคลื่อนที่ lag และ lead

:: เลือกให้ชัดว่าแต่ละแถวจะให้ window function เห็นแถวไหนบ้าง ทั้งหมดจนถึงตอนนี้ สามแถวล่าสุด หรือแถวก่อนหน้า

## ตารางยอดขายสำหรับบทนี้

บทนี้ใช้ยอดรวมของใบสั่งซื้อแต่ละใบซ้ำไปซ้ำมา เพื่อให้ตัวอย่างสั้นลง เราจะเก็บยอดของใบสั่งซื้อที่ไม่ถูกยกเลิกไว้ในตารางของเราเองชื่อ `sale` ด้วย `CREATE TABLE ... AS SELECT` (สร้างตารางใหม่จากผลของคำสั่ง SELECT) บทที่ 30 จะมีวิธีเก็บคำสั่งที่ดีกว่านี้ คือ view

```sql
CREATE TABLE sale AS
SELECT o.id, o.customer_id, o.ordered, sum(oi.qty * oi.price) AS total
FROM orders AS o JOIN order_item AS oi ON oi.order_id = o.id
WHERE o.status <> 'cancelled'
GROUP BY o.id;

SELECT * FROM sale ORDER BY ordered;
```

ได้ 13 ใบ ใบที่ 5 และ 14 ถูกยกเลิก จึงไม่อยู่ในนี้

## ยอดสะสม

**ยอดสะสม** (running total) คือผลรวมตั้งแต่แถวแรกจนถึงแถวนี้ เช่น ยอดขายของเดือนนี้จนถึงวันนี้ ยอดเงินในบัญชีหลังแต่ละรายการ ใช้ window function ก็แค่ `sum()` ที่มี `ORDER BY` อยู่ใน `OVER`:

```sql
SELECT id, ordered, total,
       sum(total) OVER (ORDER BY ordered) AS running_total
FROM sale
ORDER BY ordered;
```

`running_total` ของแต่ละแถวคือยอดของตัวเองบวกยอดทุกใบก่อนหน้า 180 แล้ว 180 + 165 = 345 แล้ว 520 ไปเรื่อยๆ จนถึง 3210 ซึ่งคือยอดขายของทั้ง 13 ใบ

ทำไมรวมแค่ถึงแถวนี้ ในบทที่ 28 `avg(price) OVER ()` ยังเห็นทุกแถวเลย คำตอบคือ **กรอบ** (frame) กรอบคือส่วนของหน้าต่างที่ฟังก์ชันมองเห็น *จากแถวปัจจุบัน* เมื่อใน `OVER` มี `ORDER BY` กรอบจะเริ่มที่แถวแรกและจบที่แถวปัจจุบัน `sum()` จึงกลายเป็นผลรวมสะสม ถ้าไม่มี `ORDER BY` กรอบคือหน้าต่างทั้งหมด

ใส่ `PARTITION BY` ยอดสะสมจะเริ่มใหม่ในทุกกลุ่ม นี่คือยอดที่ลูกค้าแต่ละคนซื้อสะสมมา ทีละใบ:

```sql
SELECT customer_id, id, ordered, total,
       sum(total) OVER (PARTITION BY customer_id ORDER BY ordered) AS customer_so_far
FROM sale
ORDER BY customer_id, ordered;
```

ลูกค้าคนที่ 1 ซื้อ 180 ใบที่สองสะสมเป็น 355 แล้วเป็น 400 ส่วนลูกค้าคนที่ 7 ซื้อไปแล้ว 865 บาทในสองใบ

## กำหนดกรอบเอง: ROWS BETWEEN

เราบอกได้ชัดๆ ว่ากรอบมีแถวไหนบ้าง ด้วย `ROWS BETWEEN จุดเริ่ม AND จุดจบ` จุดเริ่มและจุดจบเขียนได้ดังนี้:

| เขียนว่า | แปลว่า |
|---|---|
| `UNBOUNDED PRECEDING` | แถวแรกของหน้าต่าง |
| `n PRECEDING` | n แถวก่อนแถวนี้ |
| `CURRENT ROW` | แถวนี้ |
| `n FOLLOWING` | n แถวหลังแถวนี้ |
| `UNBOUNDED FOLLOWING` | แถวสุดท้ายของหน้าต่าง |

**ค่าเฉลี่ยเคลื่อนที่** (moving average) ของ 3 ใบล่าสุด ช่วยเกลี่ยยอดที่ขึ้นๆ ลงๆ ให้เห็นแนวโน้ม กรอบคือ "2 แถวก่อนหน้า ถึงแถวนี้":

```sql
SELECT id, ordered, total,
       count(*) OVER (ORDER BY ordered ROWS BETWEEN 2 PRECEDING AND CURRENT ROW) AS n,
       round(avg(total) OVER (ORDER BY ordered ROWS BETWEEN 2 PRECEDING AND CURRENT ROW), 2) AS avg_last_3
FROM sale
ORDER BY ordered;
```

`n` บอกว่ากรอบมีกี่แถว ใบแรกมีแค่ตัวเอง (1) ใบที่สองมี 2 ตั้งแต่ใบที่สามไปมี 3 เสมอ พอใบที่ 10 เข้ามาด้วยยอดแค่ 45 บาท ค่าเฉลี่ยสามใบล่าสุดก็ตกจาก 371.67 เหลือ 308.33

> [!WARN]
> ช่วงต้นๆ กรอบมีแถวน้อยกว่าที่ขอ อย่างสองแถวแรกในตัวอย่างนี้ "ค่าเฉลี่ย 3 ใบ" ของแถวแรกจริงๆ คือค่าเฉลี่ยของใบเดียว ถ้ากลัวคนอ่านเข้าใจผิด ให้แสดง `count(*)` ไว้ข้างๆ แบบนี้ หรือตัดแถวช่วงต้นทิ้ง

## กรอบตั้งต้น และกับดักของ last_value()

`first_value(x)` ให้ค่า `x` จากแถวแรกของกรอบ `last_value(x)` ให้จากแถวสุดท้ายของกรอบ ลองหาสินค้าที่ถูกที่สุดและแพงที่สุดดู:

```sql
SELECT name, price,
       first_value(name) OVER (ORDER BY price, name) AS cheapest,
       last_value(name)  OVER (ORDER BY price, name) AS dearest
FROM product
ORDER BY price, name;
```

`cheapest` ถูกต้อง เป็น Pen ทุกแถว แต่ `dearest` กลายเป็นชื่อของแถวตัวเอง! นี่คือกับดักที่มือใหม่ติดบ่อยที่สุดเรื่อง window เมื่อ `OVER` มี `ORDER BY` กรอบตั้งต้นจะจบ **ที่แถวปัจจุบัน** แถวสุดท้ายของกรอบจึงคือแถวปัจจุบันนั่นเอง วิธีแก้คือบอกให้กรอบยาวไปจนสุดหน้าต่าง:

```sql
SELECT name, price,
       last_value(name) OVER (ORDER BY price, name
                              ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS dearest
FROM product
ORDER BY price, name;
```

คราวนี้ทุกแถวได้ Cashew Nuts

`nth_value(x, n)` ให้ค่า `x` จากแถวที่ `n` ของกรอบ ใช้กรอบทั้งหน้าต่างแบบเดียวกัน ก็หาสินค้าที่ถูกเป็นอันดับสองของแต่ละหมวดได้ ส่วน `first_value` ตรงนี้ไม่ต้องกำหนดกรอบ เพราะแถวแรกอยู่ในกรอบตั้งต้นเสมอ:

```sql
SELECT category_id, name, price,
       first_value(name)  OVER (PARTITION BY category_id ORDER BY price) AS cheapest,
       nth_value(name, 2) OVER (PARTITION BY category_id ORDER BY price
                                ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS second
FROM product
ORDER BY category_id, price;
```

## lag() และ lead(): แถวก่อนหน้า แถวถัดไป

`lag(x)` ให้ค่า `x` จากแถวก่อนหน้า `lead(x)` ให้จากแถวถัดไป สองตัวนี้ไม่สนกรอบ แค่ถอยหลังหรือเดินหน้าไปตามลำดับของหน้าต่าง คำถามว่า "เปลี่ยนไปเท่าไรจากครั้งก่อน" จึงง่ายมาก:

```sql
SELECT id, ordered, total,
       lag(total)  OVER (ORDER BY ordered) AS previous,
       total - lag(total) OVER (ORDER BY ordered) AS change,
       lead(ordered) OVER (ORDER BY ordered) AS next_order
FROM sale
ORDER BY ordered;
```

แถวแรกไม่มีแถวก่อนหน้า `previous` จึงเป็น `NULL` และ `change` ก็เป็น `NULL` ด้วย (อะไรก็ตามที่คำนวณกับ `NULL` ได้ `NULL`) ยอดตกมากที่สุดคือใบที่ 10 น้อยกว่าใบที่ 9 อยู่ 445 บาท ส่วนแถวสุดท้ายไม่มี `next_order`

`lag` รับได้อีกสองค่า คือถอยกี่แถว (ไม่ใส่คือ 1) และค่าที่จะให้แทน `NULL` เมื่อไม่มีแถวนั้น ใส่ `PARTITION BY` มันจะถอยหลังเฉพาะในกลุ่ม จึงบอกได้ว่าลูกค้าแต่ละคนเว้นช่วงกี่วันระหว่างใบสั่งซื้อ:

```sql
SELECT customer_id, id, ordered,
       lag(ordered) OVER (PARTITION BY customer_id ORDER BY ordered) AS before,
       julianday(ordered) - julianday(lag(ordered) OVER (PARTITION BY customer_id ORDER BY ordered)) AS days_between,
       lag(total, 1, 0) OVER (PARTITION BY customer_id ORDER BY ordered) AS before_total
FROM sale
ORDER BY customer_id, ordered;
```

ลูกค้าคนที่ 1 กลับมาซื้ออีกหลัง 10 วัน แล้วอีก 46 วัน ใบแรกของลูกค้าแต่ละคนไม่มี `before` และ `before_total` เป็น 0 ตามที่เราขอ แทนที่จะเป็น `NULL`

## WINDOW, RANGE และ GROUPS

ถ้าหลายฟังก์ชันใช้หน้าต่างเดียวกัน เขียนซ้ำหลายรอบทั้งยาวและพิมพ์ผิดง่าย ตั้งชื่อหน้าต่างครั้งเดียวในส่วน `WINDOW` (หลัง `HAVING` ก่อน `ORDER BY`) แล้วใช้ชื่อนั้นหลัง `OVER`:

```sql
SELECT id, ordered, total,
       count(*)   OVER last3 AS n,
       sum(total) OVER last3 AS sum_last_3,
       max(total) OVER last3 AS max_last_3
FROM sale
WINDOW last3 AS (ORDER BY ordered ROWS BETWEEN 2 PRECEDING AND CURRENT ROW)
ORDER BY ordered;
```

`ROWS` นับเป็นแถว ยังมีอีกสองวิธีวัดกรอบ:

- `RANGE` วัดจาก *ค่า* ของ `ORDER BY` `RANGE BETWEEN 6 PRECEDING AND CURRENT ROW` แปลว่า "แถวที่ค่าน้อยกว่าแถวนี้ไม่เกิน 6" ถ้าเรียงด้วยเลขวัน `julianday(ordered)` ก็คือ "7 วันจนถึงวันนี้" ไม่ว่าช่วงนั้นจะมีกี่ใบ
- `GROUPS` นับเป็นกลุ่มของแถวที่ค่า `ORDER BY` เท่ากัน (peers) แทนการนับทีละแถว

จำนวนใบและยอดขายใน 7 วันจนถึงวันของแต่ละใบ:

```sql
SELECT id, ordered, total,
       count(*)   OVER week AS orders_in_7_days,
       sum(total) OVER week AS total_in_7_days
FROM sale
WINDOW week AS (ORDER BY julianday(ordered) RANGE BETWEEN 6 PRECEDING AND CURRENT ROW)
ORDER BY ordered;
```

ใบที่ 8 (15 ตุลาคม) เห็นใบที่ 7 ซึ่งมาก่อน 5 วัน จึงได้ 2 ใบ 625 บาท ส่วนใบที่ 3 (12 กันยายน) ห่างจากใบที่ 2 พอดี 7 วัน หลุดกรอบไปนิดเดียว จึงเห็นแค่ตัวเอง

ความต่างจะเห็นชัดเมื่อ `ORDER BY` มีค่าซ้ำ Highlighter กับ Potato Chips ราคา 25 เท่ากัน:

```sql
SELECT name, price,
       sum(price) OVER (ORDER BY price, id ROWS UNBOUNDED PRECEDING) AS rows_sum,
       sum(price) OVER (ORDER BY price RANGE UNBOUNDED PRECEDING) AS range_sum,
       count(*)   OVER (ORDER BY price GROUPS BETWEEN 1 PRECEDING AND 1 FOLLOWING) AS near_prices
FROM product
ORDER BY price, id;
```

(`ROWS UNBOUNDED PRECEDING` เป็นคำย่อของ "ตั้งแต่แถวแรกถึงแถวนี้") แบบ `ROWS` ยอดสะสมของ Potato Chips คือ 40 และ Highlighter คือ 65 ทีละแถว แบบ `RANGE` ได้ 65 ทั้งคู่ เพราะแถวที่ราคาเท่ากันเป็น peers กัน และ peers อยู่ในกรอบพร้อมแถวปัจจุบันเสมอ นี่คือกรอบตั้งต้นด้วย เมื่อเขียนแค่ `ORDER BY` จะได้ `RANGE BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW` ส่วน `near_prices` นับสินค้าในกลุ่มราคานี้และกลุ่มราคาที่ติดกันสองข้าง Pen เห็นตัวเองกับสองชิ้นที่ราคา 25 รวม 3 ชิ้น

> [!TIP]
> ยอดสะสมที่เรียงด้วยคอลัมน์ที่มีค่าซ้ำ (เช่น หลายใบในวันเดียวกัน) จะให้แถวที่ซ้ำกันได้ยอดเท่ากัน เพราะกรอบตั้งต้นเป็น `RANGE` ถ้าอยากให้เพิ่มทีละแถว ให้เขียน `ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW` และเติมสิ่งที่ไม่มีวันซ้ำ เช่น `id` ไว้ใน `ORDER BY`

> [!TRY]
> 1. แสดงลูกค้าตามลำดับวันที่สมัคร พร้อมจำนวนสมาชิกของร้านหลังลูกค้าแต่ละคนสมัคร
> 2. แสดงยอดของใบสั่งซื้อใบก่อนหน้าของลูกค้าคนเดียวกัน สำหรับทุกใบใน `sale`
> 3. สำหรับทุกใบใน `sale` รวมยอดของใบนั้นกับยอดของใบที่มาก่อนหน้ามันหนึ่งใบ

```sql answer
SELECT name, joined, count(*) OVER (ORDER BY joined) AS members_so_far
FROM customer
ORDER BY joined;

SELECT customer_id, id, ordered, total,
       lag(total) OVER (PARTITION BY customer_id ORDER BY ordered) AS previous_total
FROM sale
ORDER BY customer_id, ordered;

SELECT id, ordered, total,
       sum(total) OVER (ORDER BY ordered ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) AS last_two
FROM sale
ORDER BY ordered;
```
