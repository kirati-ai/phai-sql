# JOIN: อ่านหลายตารางพร้อมกัน

:: ต่อตารางที่โยงกันด้วยเลข id ให้ได้คำตอบเดียว ใบสั่งซื้อพร้อมชื่อลูกค้า รายการพร้อมชื่อสินค้า

## ทำไมข้อมูลถูกแยกเป็นหลายตาราง

ดูตาราง `product` อีกครั้ง สินค้าไม่ได้เก็บชื่อหมวดไว้ตรงๆ แต่เก็บเลข `category_id`:

```sql
SELECT id, name, category_id FROM product WHERE id <= 4;
```

ทำไมไม่เขียน `Drinks` ลงไปเลย? เพราะถ้าวันหนึ่งร้านเปลี่ยนชื่อหมวด `Drinks` เป็น `Beverages` ต้องตามแก้สินค้าทุกชิ้นในหมวด ถ้าแก้ไม่ครบ ข้อมูลก็ขัดกันเอง แต่ถ้าชื่อหมวดอยู่ที่เดียวในตาราง `category` แก้แถวเดียวก็จบ ใบสั่งซื้อก็เหมือนกัน เก็บแค่ `customer_id` ไม่ต้องจดชื่อ เมือง เบอร์โทรของลูกค้าซ้ำทุกใบ

การแยกแบบนี้ทำให้ข้อมูลถูกต้องและไม่ซ้ำ แต่เวลาอ่าน เราอยากเห็นชื่อ ไม่ใช่เลข จึงต้อง **ต่อ** ตารางกลับเข้าด้วยกัน คือ `JOIN`

## INNER JOIN ... ON

เขียนตารางแรกหลัง `FROM` ตารางที่สองหลัง `JOIN` แล้วบอกหลัง `ON` ว่าแถวของสองตารางคู่กันเมื่อไร:

```sql
SELECT product.name, category.name
FROM product
JOIN category ON product.category_id = category.id
ORDER BY product.id;
```

ฐานข้อมูลจับคู่สินค้าทุกชิ้นกับหมวดที่ `id` ตรงกับ `category_id` ของมัน ได้ 12 แถว สินค้าละแถว

สองตารางมีคอลัมน์ชื่อ `name` ทั้งคู่ จึงต้องเขียน `ตาราง.คอลัมน์` ให้รู้ว่าหมายถึงตัวไหน และผลลัพธ์มีหัวคอลัมน์ `name` ซ้ำสองอัน ควรตั้งชื่อใหม่ด้วย `AS` ให้อ่านรู้เรื่อง (ดูตัวอย่างถัดไป)

`JOIN` เฉยๆ กับ `INNER JOIN` คือคำสั่งเดียวกัน คำว่า **inner** แปลว่า เอาเฉพาะแถวที่หาคู่เจอ แถวไหนไม่มีคู่จะไม่อยู่ในผล (บทที่ 12 จะพูดถึงแถวที่ไม่มีคู่)

## ชื่อย่อของตาราง

ชื่อตารางยาวๆ เขียนซ้ำหลายครั้งก็เหนื่อย ตั้ง **ชื่อย่อ** (alias) หลังชื่อตารางได้ จะมี `AS` หรือไม่ก็ได้:

```sql
SELECT o.id, o.ordered, c.name AS customer, o.status
FROM orders AS o
JOIN customer AS c ON c.id = o.customer_id
ORDER BY o.id;
```

ใบสั่งซื้อทั้ง 15 ใบพร้อมชื่อลูกค้า `o` คือ `orders` และ `c` คือ `customer` ตั้งแล้วต้องใช้ชื่อย่อตลอดทั้งคำสั่ง

`JOIN` ใช้ร่วมกับทุกอย่างที่เรียนมาได้ `WHERE`, `ORDER BY`, `GROUP BY` เช่น ใบสั่งซื้อของลูกค้าในกรุงเทพฯ ที่ยังไม่ได้ส่ง:

```sql
SELECT o.id, c.name, c.city, o.status
FROM orders o
JOIN customer c ON c.id = o.customer_id
WHERE c.city = 'Bangkok' AND o.status = 'paid'
ORDER BY o.id;
```

ได้ 5 ใบ ของลูกค้ากรุงเทพฯ 3 คน `WHERE` ใช้คอลัมน์จากตารางไหนก็ได้ที่ต่อเข้ามา

## รายการในใบสั่งซื้อ: ชื่อสินค้าและยอดแต่ละบรรทัด

ตาราง `order_item` มีแต่ตัวเลข ต่อกับ `product` เพื่อเอาชื่อสินค้ามาแสดง แล้วคำนวณยอดของแต่ละบรรทัด:

```sql
SELECT i.order_id, p.name AS product, i.qty, i.price, i.qty * i.price AS line_total
FROM order_item i
JOIN product p ON p.id = i.product_id
WHERE i.order_id = 9
ORDER BY p.name;
```

ใบที่ 9 มี 3 บรรทัด รวมกันได้ 490 บาท ตรงกับที่นับในบทที่ 9

> [!NOTE]
> `order_item` เก็บราคาของตัวเอง (`i.price`) ซึ่งเป็นราคา *ตอนขาย* ส่วน `p.price` คือราคา *วันนี้* ถ้าวันหนึ่งร้านขึ้นราคา ใบสั่งซื้อเก่าก็ยังถูกต้อง ยอดขายจึงต้องคิดจาก `i.price` เสมอ

## ต่อสามตารางขึ้นไป

ใส่ `JOIN` ต่อกันได้เรื่อยๆ แต่ละตัวมี `ON` ของตัวเอง ทุกบรรทัดของใบสั่งซื้อ พร้อมวันที่ ลูกค้า สินค้า และหมวด เท่ากับต่อห้าตาราง:

```sql
SELECT o.id AS order_id, o.ordered, c.name AS customer, p.name AS product, cat.name AS category, i.qty
FROM order_item i
JOIN orders   o   ON o.id   = i.order_id
JOIN customer c   ON c.id   = o.customer_id
JOIN product  p   ON p.id   = i.product_id
JOIN category cat ON cat.id = p.category_id
ORDER BY o.id, p.name;
```

ได้ 28 แถว เท่ากับจำนวนแถวใน `order_item` เพราะแต่ละบรรทัดหาใบสั่งซื้อ ลูกค้า สินค้า และหมวดได้หนึ่งเดียวเสมอ

อ่าน `JOIN` ยาวๆ ให้อ่านเป็นทางเดิน: จากบรรทัด (`order_item`) ไปหาใบสั่งซื้อ (`orders`) จากใบสั่งซื้อไปหาลูกค้า (`customer`) และจากบรรทัดไปหาสินค้า (`product`) แล้วไปหาหมวด (`category`)

ต่อแล้วจัดกลุ่มก็ได้ ยอดซื้อของลูกค้าแต่ละคน ไม่นับใบที่ยกเลิก:

```sql
SELECT c.name AS customer, count(DISTINCT o.id) AS orders, sum(i.qty * i.price) AS spent
FROM customer c
JOIN orders o     ON o.customer_id = c.id
JOIN order_item i ON i.order_id = o.id
WHERE o.status <> 'cancelled'
GROUP BY c.id, c.name
ORDER BY spent DESC, c.name;
```

`Wichai Saelim` ซื้อมากที่สุด 865 บาท ผลมี 8 คน ลูกค้าอีก 2 คนที่ไม่เคยสั่งซื้อหายไป เพราะ `JOIN` หาใบสั่งซื้อคู่กับเขาไม่เจอ บทที่ 12 จะเก็บคนเหล่านี้กลับมา

`count(DISTINCT o.id)` สำคัญตรงนี้ หลังต่อกับ `order_item` ใบสั่งซื้อหนึ่งใบกลายเป็นหลายแถว (บรรทัดละแถว) ถ้าใช้ `count(*)` จะนับบรรทัด ไม่ใช่ใบ

## USING เมื่อชื่อคอลัมน์ตรงกัน

ถ้าคอลัมน์ที่ใช้จับคู่ชื่อเหมือนกันทั้งสองตาราง เขียน `USING (ชื่อ)` แทน `ON` ได้ ร้านเราตั้งชื่อต่างกัน (`orders.id` กับ `order_item.order_id`) เลยใช้ไม่ได้ ลองสร้างตารางโปรโมชันเล็กๆ ที่มีคอลัมน์ `product_id` เหมือน `order_item` (การสร้างตารางอยู่ในบทที่ 16 และ 20 ตอนนี้รันตามได้เลย):

```sql
CREATE TABLE promo (product_id INTEGER, discount INTEGER);
INSERT INTO promo VALUES (1, 10), (7, 5), (11, 2);
```

```sql
SELECT order_id, product_id, qty, discount
FROM order_item
JOIN promo USING (product_id)
ORDER BY order_id, product_id;
```

ได้ 11 บรรทัด คือทุกบรรทัดที่ขายสินค้าเลข 1, 7 หรือ 11 ซึ่งมีโปรโมชัน

`USING (product_id)` เท่ากับ `ON order_item.product_id = promo.product_id` และคอลัมน์ `product_id` เขียนได้เฉยๆ โดยไม่ต้องบอกตาราง เพราะสองตารางมีค่าเท่ากันอยู่แล้ว

## error: ambiguous column name

ถ้าเขียนชื่อคอลัมน์ที่มีในทั้งสองตาราง โดยไม่บอกว่าเป็นของตารางไหน ฐานข้อมูลเลือกให้ไม่ได้:

```sql error
SELECT id, name FROM product p JOIN category c ON p.category_id = c.id;
```

**ambiguous** แปลว่า กำกวม `id` มีทั้งใน `product` และ `category` วิธีแก้คือใส่ชื่อตาราง (หรือชื่อย่อ) นำหน้าทุกคอลัมน์ที่ชื่อซ้ำ:

```sql
SELECT p.id, p.name, c.name AS category FROM product p JOIN category c ON p.category_id = c.id ORDER BY p.id;
```

> [!TIP]
> ในคำสั่งที่มี `JOIN` ใส่ชื่อย่อนำหน้า *ทุก* คอลัมน์ ถึงชื่อนั้นจะไม่ซ้ำก็ตาม คนอ่านจะรู้ทันทีว่าคอลัมน์มาจากตารางไหน และวันหนึ่งที่มีคนเพิ่มคอลัมน์ชื่อเดียวกันในอีกตาราง คำสั่งก็ไม่พัง

> [!WARN]
> อย่าลืม `ON` SQLite ยอมให้เขียน `JOIN` โดยไม่มี `ON` แล้วจับคู่ *ทุกแถวกับทุกแถว* สินค้า 12 ชิ้นกับหมวด 4 หมวดได้ 48 แถว ทั้งที่สินค้าแต่ละชิ้นอยู่หมวดเดียว ถ้าผลลัพธ์มีแถวมากเกินคาด ให้ตรวจ `ON` ก่อน

```sql
SELECT count(*) FROM product JOIN category;
```

> [!TRY]
> 1. แสดงชื่อสินค้า ราคา และชื่อหมวด ของสินค้าที่ราคาเกิน 50 บาท เรียงตามราคา
> 2. แสดงทุกบรรทัดของใบสั่งซื้อเลขที่ 6: ชื่อสินค้า จำนวน และยอดของบรรทัด
> 3. ลูกค้าจากเชียงใหม่ (`Chiang Mai`) สั่งซื้อใบไหนบ้าง แสดงเลขใบ วันที่ และชื่อลูกค้า
> 4. ยอดขายของแต่ละหมวด (ชื่อหมวด) เฉพาะใบที่ส่งแล้ว (`shipped`)

```sql answer
SELECT p.name, p.price, c.name AS category FROM product p JOIN category c ON c.id = p.category_id WHERE p.price > 50 ORDER BY p.price;
SELECT p.name, i.qty, i.qty * i.price AS line_total FROM order_item i JOIN product p ON p.id = i.product_id WHERE i.order_id = 6 ORDER BY p.name;
SELECT o.id, o.ordered, c.name FROM orders o JOIN customer c ON c.id = o.customer_id WHERE c.city = 'Chiang Mai' ORDER BY o.id;
SELECT cat.name, sum(i.qty * i.price) AS sales FROM order_item i JOIN orders o ON o.id = i.order_id JOIN product p ON p.id = i.product_id JOIN category cat ON cat.id = p.category_id WHERE o.status = 'shipped' GROUP BY cat.name ORDER BY sales DESC;
```
