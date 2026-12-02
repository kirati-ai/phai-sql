# UPDATE และ DELETE: แก้และลบข้อมูล

:: ราคาขึ้น ลูกค้าย้ายบ้าน ใบสั่งซื้อที่ยกเลิกต้องลบทิ้ง บทนี้คือการแก้แถวที่มีอยู่แล้วและลบแถวออก โดยไม่กระทบแถวอื่น

## แก้แถวด้วย UPDATE

`UPDATE` ใช้แก้แถวที่อยู่ในตารางแล้ว หลัง `SET` คือคอลัมน์กับค่าใหม่ หลัง `WHERE` คือแถวที่จะแก้ น้ำส้ม (Orange Juice) ของหมด เพิ่งได้ของเข้ามา 60 ขวด:

```sql
UPDATE product SET stock = 60 WHERE id = 3;
SELECT id, name, stock FROM product WHERE id = 3;
```

เปลี่ยน 1 แถว และเปลี่ยนแค่แถวนั้น สินค้าอื่นยังมีจำนวนเท่าเดิม `WHERE` ตรงนี้ทำงานเหมือนใน `SELECT` ทุกอย่าง (บทที่ 3 และ 4)

## หลายคอลัมน์ และค่าที่คำนวณได้

แก้หลายคอลัมน์ใน `SET` เดียวได้ คั่นด้วยจุลภาค ลูกค้าเลข 3 ย้ายไปเชียงราย และมีเบอร์โทรแล้ว:

```sql
UPDATE customer SET city = 'Chiang Rai', phone = '089-000-1234' WHERE id = 3;
SELECT * FROM customer WHERE id = 3;
```

ค่าใหม่คำนวณจากค่าเดิมได้ เครื่องดื่มขึ้นราคา 10% ทุกแถวให้ `price` เป็นราคาเดิมคูณ 1.1 แล้วปัดเป็นสตางค์:

```sql
UPDATE product SET price = round(price * 1.1, 2) WHERE category_id = 1;
SELECT id, name, price FROM product WHERE category_id = 1;
```

เครื่องดื่มมี 3 ชิ้น จึงเปลี่ยน 3 แถว ชื่อคอลัมน์ทางขวาของ `=` หมายถึงค่า *ก่อน* แก้ ดังนั้น `stock = stock + 20` คือบวกเพิ่ม 20 จากที่แต่ละแถวมีอยู่

> [!TIP]
> ทำไมต้อง `round` เพราะ `55 * 1.1` ในคอมพิวเตอร์ไม่ได้ 60.5 พอดี ทศนิยมถูกเก็บเป็นเลขฐานสอง ผลจึงเกินไปนิดเดียว เงินที่คำนวณได้ควรปัดให้เหลือ 2 ตำแหน่ง

## ดูก่อนแก้: เมื่อลืม WHERE

`UPDATE` หรือ `DELETE` ที่ไม่มี `WHERE` จะเปลี่ยน **ทุกแถว** ในตาราง และฐานข้อมูลไม่ถามว่า "แน่ใจไหม" เพื่อดูให้เห็นโดยไม่ทำร้านเสียหาย เราคัดลอกตารางสินค้าไว้ก่อน (`CREATE TABLE ... AS SELECT` สร้างตารางจากผลลัพธ์ บทที่ 20 จะเล่าต่อ):

```sql
CREATE TABLE product_copy AS SELECT * FROM product;
UPDATE product_copy SET price = 0;
```

```sql
SELECT name, price FROM product_copy LIMIT 4;
```

ลืมไปบรรทัดเดียว สินค้าทั้ง 12 ชิ้นกลายเป็นของแจกฟรี ถ้าเป็นตารางจริงคงเป็นวันที่แย่มาก

> [!WARN]
> ก่อน `UPDATE` หรือ `DELETE` ให้รัน `SELECT` ด้วย **`WHERE` เดียวกัน** ก่อนทุกครั้ง จะเห็นตรงๆ ว่าแถวไหนจะถูกเปลี่ยน ถ้าตรงกับที่ตั้งใจ ค่อยเปลี่ยน `SELECT ... FROM` เป็น `UPDATE ... SET` (หรือ `DELETE FROM`) โดยไม่แตะ `WHERE`

ลองทำเป็นนิสัย สินค้าที่ของหมดให้เติมเป็น 10 ชิ้น ดูก่อน:

```sql
SELECT id, name, stock FROM product WHERE stock = 0;
```

มีชิ้นเดียว (น้ำส้มมี 60 ขวดแล้ว) ใช้ `WHERE` เดิม คราวนี้แก้จริง:

```sql
UPDATE product SET stock = 10 WHERE stock = 0;
```

`changes()` บอกว่าคำสั่ง `INSERT`, `UPDATE` หรือ `DELETE` ล่าสุดเปลี่ยนไปกี่แถว มีประโยชน์ในโปรแกรมที่ไม่มีข้อความ "เปลี่ยน 1 แถว" ให้ดู:

```sql
SELECT changes();
```

## คำสั่งย่อยใน SET และ UPDATE ... FROM

ค่าใหม่มาจากตารางอื่นได้ ด้วยคำสั่งย่อย (subquery บทที่ 13) ใบสั่งซื้อที่ 10 จ่ายเงินแล้วแต่ยังไม่ได้ส่ง ร้านตัดสินใจคิดราคาตามราคาวันนี้:

```sql
UPDATE order_item
SET price = (SELECT price FROM product WHERE product.id = order_item.product_id)
WHERE order_id = 10;
SELECT * FROM order_item WHERE order_id = 10;
```

คำสั่งย่อยรันหนึ่งครั้งต่อแถวที่ถูกแก้ และ `order_item.product_id` คือสินค้าของแถวนั้น ชาเขียว (Green Tea) จึงได้ราคาใหม่

`UPDATE ... FROM` นำตารางอื่นมาเชื่อมกับตารางที่จะแก้ ใบสั่งซื้อที่ 9 กำลังจะส่งของ สินค้าแต่ละชิ้นต้องลดจำนวนลงตามที่ใบนี้สั่ง:

```sql
SELECT product_id, qty FROM order_item WHERE order_id = 9 ORDER BY product_id;
```

```sql
UPDATE product
SET stock = product.stock - item.qty
FROM order_item AS item
WHERE item.product_id = product.id AND item.order_id = 9;
UPDATE orders SET status = 'shipped' WHERE id = 9;
```

```sql
SELECT id, name, stock FROM product WHERE id IN (1, 4, 6);
```

กาแฟจาก 120 เหลือ 118 ครัวซองต์จาก 30 เหลือ 26 ชีสเค้กจาก 8 เหลือ 6

> [!NOTE]
> เขียนตารางที่จะแก้ด้วยชื่อจริงของมัน (`product`) ไม่ต้องตั้งชื่อย่อด้วย `AS` เพราะ phai-sql ไม่รับชื่อย่อบนตารางของ `UPDATE` และ `DELETE` ส่วนตารางหลัง `FROM` ตั้งชื่อย่อได้ตามปกติ (`order_item AS item`) และถ้า `FROM` เจอหลายแถวสำหรับแถวที่จะแก้แถวเดียว จะถูกใช้แค่แถวเดียว จึงควรเชื่อมด้วยเงื่อนไขที่เจอแถวเดียว

## ลบแถวด้วย DELETE

`DELETE FROM` ใช้ลบแถว `WHERE` บอกว่าแถวไหน ใบสั่งซื้อที่ 14 ถูกยกเลิก ร้านอยากลบทิ้ง ลองลบใบสั่งซื้อดู:

```sql error
DELETE FROM orders WHERE id = 14;
```

ฐานข้อมูลไม่ยอม เพราะใน `order_item` ยังมีรายการที่อ้างถึงใบที่ 14 อยู่ (foreign key บทที่ 22) ถ้าลบใบสั่งซื้อไป รายการเหล่านั้นจะอ้างถึงสิ่งที่ไม่มีอยู่ ต้องลบรายการก่อน แล้วค่อยลบใบสั่งซื้อ:

```sql
DELETE FROM order_item WHERE order_id = 14;
DELETE FROM orders WHERE id = 14;
SELECT changes();
```

รายการ 1 แถวของใบนี้ถูกลบก่อน แล้วจึงลบใบสั่งซื้อ `WHERE` ของ `DELETE` ใช้ได้ทุกอย่างเหมือน `WHERE` ของ `SELECT` รวมทั้งคำสั่งย่อย ใบสั่งซื้อที่ยกเลิกอีกใบ (เลข 5) ลบแบบเดียวกัน โดยเลือกจากสถานะ:

```sql
DELETE FROM order_item WHERE order_id IN (SELECT id FROM orders WHERE status = 'cancelled');
DELETE FROM orders WHERE status = 'cancelled';
SELECT count(*) FROM orders;
```

จาก 15 ใบ เหลือ 13 ใบ แถวที่ลบแล้วหายไปเลย ไม่มีถังขยะให้กู้คืน บทที่ 19 จะสอนวิธีลองเปลี่ยนแล้วยกเลิกได้ (`ROLLBACK`)

> [!TRY]
> 1. เปลี่ยนราคาปากกา (Pen, `id` 11) เป็น 18 บาท
> 2. เพิ่มจำนวนคงเหลือของสินค้าหมวดขนม (Snacks, `category_id` 3) ทุกชิ้นอีกชิ้นละ 10 แล้วดูว่าเปลี่ยนไปกี่แถวด้วย `changes()`
> 3. ลบลูกค้าที่ไม่เคยสั่งซื้อเลย ดูด้วย `SELECT` ก่อนลบ

```sql answer
UPDATE product SET price = 18 WHERE id = 11;
UPDATE product SET stock = stock + 10 WHERE category_id = 3;
SELECT changes();
SELECT id, name FROM customer WHERE id NOT IN (SELECT customer_id FROM orders);
DELETE FROM customer WHERE id NOT IN (SELECT customer_id FROM orders);
```
