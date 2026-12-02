# UNION: รวมผลของหลาย SELECT

:: เอาผลของ SELECT หลายตัวมาต่อกัน หาส่วนที่ซ้ำกัน หรือส่วนที่ต่างกัน

## เตรียมตารางผู้จัดส่ง

บทนี้ต้องมีข้อมูลสองที่ที่หน้าตาคล้ายกัน ร้านเราซื้อของจากผู้จัดส่ง (supplier) 3 ราย มาสร้างตารางเก็บไว้ (การสร้างตารางอยู่ในบทที่ 16 และ 20 ตอนนี้รันตามได้เลย):

```sql
CREATE TABLE supplier (id INTEGER PRIMARY KEY, name TEXT NOT NULL, city TEXT, phone TEXT);
INSERT INTO supplier VALUES
  (1, 'Northern Beans', 'Chiang Mai', '053-111-222'),
  (2, 'City Flour', 'Bangkok', '02-333-4444'),
  (3, 'Southern Nuts', 'Hat Yai', NULL);
```

## UNION ALL: ต่อผลลัพธ์เป็นก้อนเดียว

`JOIN` ต่อตาราง *ด้านข้าง* (ได้คอลัมน์เพิ่ม) ส่วน `UNION` ต่อผลลัพธ์ *ด้านล่าง* (ได้แถวเพิ่ม) เช่น สมุดรายชื่อติดต่อ รวมลูกค้ากับผู้จัดส่งไว้ในรายการเดียว:

```sql
SELECT name, phone, 'customer' AS kind FROM customer
UNION ALL
SELECT name, phone, 'supplier' FROM supplier
ORDER BY name;
```

ได้ 13 แถว ลูกค้า 10 บวกผู้จัดส่ง 3 คอลัมน์ `kind` เป็นข้อความคงที่ที่เราใส่เอง ให้รู้ว่าแต่ละแถวมาจากไหน

## UNION กับ UNION ALL

`UNION ALL` เอาทุกแถวมาต่อกันตรงๆ ส่วน `UNION` (ไม่มี ALL) **ตัดแถวที่ซ้ำ** ออกด้วย เหมือน `DISTINCT` ลองดูเมืองของทั้งสองตาราง:

```sql
SELECT city FROM customer
UNION
SELECT city FROM supplier;
```

ได้ 5 เมืองไม่ซ้ำกัน ถ้าใช้ `UNION ALL` จะได้ครบ 13 แถว `Bangkok` ซ้ำ 5 ครั้ง (ลูกค้า 4 ผู้จัดส่ง 1):

```sql
SELECT city FROM customer
UNION ALL
SELECT city FROM supplier;
```

> [!TIP]
> ถ้ารู้ว่าไม่มีแถวซ้ำ หรืออยากเก็บแถวซ้ำไว้ ใช้ `UNION ALL` มันเร็วกว่า เพราะฐานข้อมูลไม่ต้องคอยเทียบหาแถวซ้ำ ใช้ `UNION` เฉพาะตอนที่ต้องการตัดแถวซ้ำจริงๆ

## กฎของการรวม

**1. จำนวนคอลัมน์ต้องเท่ากัน** ทุก `SELECT` ต้องได้คอลัมน์จำนวนเท่ากัน ไม่งั้นฐานข้อมูลไม่รู้จะต่ออย่างไร:

```sql error
SELECT name, phone FROM customer
UNION
SELECT name FROM supplier;
```

ต่อกันตามลำดับคอลัมน์ ไม่ใช่ตามชื่อ คอลัมน์ที่ 1 ต่อกับคอลัมน์ที่ 1 ถ้าเผลอสลับลำดับ ชื่อจะไปปนกับเบอร์โทร โดยไม่มี error เตือน

**2. ชื่อคอลัมน์มาจาก SELECT แรก** ตั้งชื่อด้วย `AS` ที่ `SELECT` แรก แล้ว `ORDER BY` ใช้ชื่อนั้น:

```sql
SELECT name AS contact, city FROM customer
UNION ALL
SELECT name, city FROM supplier
ORDER BY city, contact;
```

**3. ORDER BY และ LIMIT อยู่ท้ายสุดที่เดียว** มันเรียงผลที่รวมแล้วทั้งก้อน จะใส่ `ORDER BY` ไว้หลัง `SELECT` ตัวแรก (ก่อน `UNION`) ไม่ได้ ฐานข้อมูลจะปฏิเสธคำสั่ง แบบนี้ผิด:

```sql norun
SELECT city FROM customer ORDER BY city   -- ผิด: ORDER BY ก่อน UNION
UNION
SELECT city FROM supplier;
```

> [!WARN]
> ให้ `ORDER BY` ใช้ชื่อคอลัมน์จาก `SELECT` แรก (หรือเลขลำดับคอลัมน์ เช่น `ORDER BY 1`) SQLite ยอมให้ใช้ชื่อจาก `SELECT` อื่นด้วยในบางกรณี แต่ phai-sql และฐานข้อมูลอื่นหลายตัวไม่ยอม เขียนแบบนี้จะใช้ได้ทุกที่

## INTERSECT และ EXCEPT

นอกจากต่อกัน ยังเทียบผลของสอง `SELECT` ได้อีกสองแบบ:

| คำ | ได้อะไร |
|---|---|
| `UNION` | แถวที่อยู่ในข้างไหนก็ได้ |
| `INTERSECT` | แถวที่อยู่ใน **ทั้งสอง** ข้าง |
| `EXCEPT` | แถวที่อยู่ใน **ข้างแรก แต่ไม่อยู่ในข้างหลัง** |

เมืองที่มีทั้งลูกค้าและผู้จัดส่ง:

```sql
SELECT city FROM customer
INTERSECT
SELECT city FROM supplier;
```

เมืองที่มีลูกค้า แต่ไม่มีผู้จัดส่ง:

```sql
SELECT city FROM customer
EXCEPT
SELECT city FROM supplier;
```

`INTERSECT` และ `EXCEPT` ตัดแถวซ้ำเหมือน `UNION` ส่วน `EXCEPT` สลับข้างแล้วผลเปลี่ยน ลองสลับดูจะได้ `Hat Yai` เมืองที่มีผู้จัดส่งแต่ไม่มีลูกค้า

## ใช้งานจริง: สินค้าที่ต้องดูแล

ร้านอยากรู้สองเรื่อง เรื่องแรก สินค้าที่มีของในคลัง แต่ไม่เคยขายได้เลย (ของค้างสต็อก):

```sql
SELECT id FROM product WHERE stock > 0
EXCEPT
SELECT product_id FROM order_item;
```

ไม่มีแถว แปลว่าข่าวดี สินค้าทุกชิ้นที่มีของขายออกไปแล้วอย่างน้อยครั้งหนึ่ง ผลว่างก็เป็นคำตอบเหมือนกัน

เรื่องที่สอง สินค้าที่เคยขายได้ แต่ตอนนี้ของหมด (ควรสั่งเพิ่ม) แล้วเอาชื่อมาแสดงด้วย `IN` จากบทที่ 13:

```sql
SELECT id, name, stock FROM product
WHERE id IN (
  SELECT product_id FROM order_item
  EXCEPT
  SELECT id FROM product WHERE stock > 0
);
```

`Orange Juice` ขายได้แล้ว แต่เหลือ 0 ชิ้น (`Highlighter` ก็หมด แต่ไม่เคยขายได้ จึงไม่อยู่ในรายการ)

ลูกค้าที่สมัครแล้วแต่ยังไม่เคยสั่งซื้อ ก็เขียนด้วย `EXCEPT` ได้ สั้นกว่า `LEFT JOIN` ในบทที่ 12:

```sql
SELECT id FROM customer
EXCEPT
SELECT customer_id FROM orders;
```

ได้เลข 9 กับ 10 สองคนเดิมที่เจอในบทที่ 12

> [!TRY]
> 1. รายชื่อเมืองทั้งหมดของลูกค้าและผู้จัดส่ง ไม่ซ้ำกัน เรียงตามตัวอักษร
> 2. สมุดโทรศัพท์: ชื่อกับเบอร์โทรของลูกค้าและผู้จัดส่ง เฉพาะคนที่มีเบอร์ เรียงตามชื่อ
> 3. ลูกค้า (`customer_id`) คนไหนสั่งซื้อทั้งในเดือนตุลาคมและพฤศจิกายน 2026

```sql answer
SELECT city FROM customer UNION SELECT city FROM supplier ORDER BY city;
SELECT name, phone FROM customer WHERE phone IS NOT NULL UNION ALL SELECT name, phone FROM supplier WHERE phone IS NOT NULL ORDER BY name;
SELECT customer_id FROM orders WHERE ordered LIKE '2026-10-%' INTERSECT SELECT customer_id FROM orders WHERE ordered LIKE '2026-11-%';
```
