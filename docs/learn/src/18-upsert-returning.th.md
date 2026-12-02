# UPSERT และ RETURNING

:: "เพิ่มแถวนี้ ถ้ามีอยู่แล้วก็แก้แทน" เป็นงานที่โปรแกรมทำบ่อยที่สุดอย่างหนึ่ง SQL ทำได้ในคำสั่งเดียว และ RETURNING บอกว่าการเปลี่ยนนั้นได้ผลอะไร

## เมื่อแถวอาจมีอยู่แล้ว

บทที่ 16 เราเห็นแล้วว่าเพิ่มแถวที่คีย์หรือค่า `UNIQUE` ซ้ำกับแถวเดิมจะเกิด error แต่บ่อยครั้งโปรแกรมไม่รู้ล่วงหน้า เช่น ใบส่งของอาจมีทั้งสินค้าใหม่และสินค้าที่ร้านขายอยู่แล้ว หรือแถวของตัวนับอาจยังไม่มีก็ได้ แทนที่จะ `SELECT` ดูก่อนแล้วค่อยเลือกว่าจะ `INSERT` หรือ `UPDATE` เราบอก SQL ได้เลยว่าถ้าแถวมีอยู่แล้วให้ทำอย่างไร การเพิ่มหรือแก้ในคำสั่งเดียวนี้เรียกว่า **upsert** (update + insert)

## INSERT OR IGNORE: มีแล้วก็ข้ามไป

`INSERT OR IGNORE` เพิ่มแถวที่เพิ่มได้ และข้ามแถวที่ผิดกฎไปเงียบๆ:

```sql
INSERT OR IGNORE INTO category (name) VALUES ('Drinks'), ('Frozen');
SELECT * FROM category;
```

เปลี่ยน 1 แถว `Frozen` เข้ามาใหม่ ส่วน `Drinks` มีอยู่แล้วจึงถูกข้าม โดยไม่มี error

> [!WARN]
> `OR IGNORE` ข้ามแถวที่ผิดกฎ **ข้อไหนก็ได้** (`NOT NULL`, `UNIQUE`, `CHECK`) ไม่ใช่แค่ข้อที่เราคิดไว้ และไม่บอกอะไรเลย แถวที่พิมพ์ผิดจะหายไปเฉยๆ ถ้าตั้งใจว่า "คีย์ซ้ำก็ข้ามไป" ให้เขียนตรงๆ ด้วย `ON CONFLICT ... DO NOTHING` (หัวข้อถัดไป)

## INSERT OR REPLACE: ลบแล้วเพิ่มใหม่

`INSERT OR REPLACE` (เขียนว่า `REPLACE INTO` ก็ได้) ฟังดูเหมือน "แก้แถวที่มีอยู่" แต่ไม่ใช่ เมื่อแถวใหม่ชนกับแถวเดิม แถวเดิมจะถูก **ลบ** แล้วเพิ่มแถวใหม่แทนที่ คอลัมน์ที่เราไม่ได้ให้ค่าจะได้ค่าเริ่มต้น ไม่ใช่ค่าเดิม ลองดูจำนวนปากกาในร้าน:

```sql
SELECT * FROM product WHERE id = 11;
```

```sql
INSERT OR REPLACE INTO product (id, name, category_id, price) VALUES (11, 'Pen', 4, 18);
SELECT * FROM product WHERE id = 11;
```

ราคาเป็น 18 ตามที่ตั้งใจ แต่ปากกา 300 ด้ามในร้านกลายเป็น 0 เพราะแถวใหม่ไม่มี `stock` จึงได้ค่าเริ่มต้น และเพราะ `REPLACE` คือการลบแล้วเพิ่ม มันจึงทำให้ trigger ของการลบ (บทที่ 31) และการกระทำของ foreign key กับแถวเดิม (บทที่ 22) ทำงานด้วย

> [!TIP]
> ใช้ `REPLACE` เฉพาะเมื่อแถวใหม่บอกครบทุกอย่างทุกคอลัมน์ ถ้าอยากแก้บางคอลัมน์ของแถวที่อาจมีอยู่ ใช้ `ON CONFLICT ... DO UPDATE`

## ON CONFLICT: บอกให้ชัดว่าทำอะไร

upsert ตัวจริงคือ `INSERT ... ON CONFLICT (คอลัมน์) DO ...` คอลัมน์ในวงเล็บคือคีย์หรือคอลัมน์ `UNIQUE` ที่เราคาดว่าจะชนกัน หลัง `DO` คือสิ่งที่ให้ทำเมื่อชน

`DO NOTHING` ข้ามแถวนั้นไป เหมือน `OR IGNORE` แต่เฉพาะการชนข้อนั้น:

```sql
INSERT INTO category (name) VALUES ('Snacks') ON CONFLICT (name) DO NOTHING;
```

ไม่มีแถวเปลี่ยน และไม่มี error ส่วน `DO UPDATE SET` จะแก้แถวที่มีอยู่แทน ของมาส่งที่ร้าน มีมันฝรั่งทอด (Potato Chips) ที่ร้านขายอยู่แล้ว กับข้าวเกรียบ (Rice Crackers) ที่ยังไม่มี สินค้าที่มีอยู่ให้บวกจำนวนที่มาส่งเข้าไป สินค้าใหม่ให้เพิ่มเข้าตาราง:

```sql
INSERT INTO product (id, name, category_id, price, stock) VALUES
  (7,  'Potato Chips',  3, 25, 50),
  (13, 'Rice Crackers', 3, 30, 40)
ON CONFLICT (id) DO UPDATE SET stock = stock + excluded.stock;
SELECT * FROM product WHERE category_id = 3;
```

เปลี่ยน 2 แถว มันฝรั่งทอดจาก 200 เป็น 250 และข้าวเกรียบเข้ามาใหม่ 40 ห่อ ใน `DO UPDATE` ชื่อคอลัมน์เฉยๆ (`stock`) คือค่าของแถวที่มีอยู่แล้ว ส่วน **`excluded.stock`** คือค่าที่ `INSERT` พยายามเพิ่ม (แถวที่ "ถูกกันออกไป")

ตัวนับคือตัวอย่างคลาสสิกของ upsert ตารางเล็กๆ นี้นับว่าหน้าสินค้าแต่ละชิ้นถูกเปิดดูกี่ครั้ง (`CREATE TABLE` อยู่ในบทที่ 20):

```sql
CREATE TABLE product_view (
  product_id INTEGER PRIMARY KEY,
  views      INTEGER NOT NULL
);
```

ทุกครั้งที่มีคนเปิดหน้าสินค้า ใช้คำสั่งเดิม ครั้งแรกจะเพิ่มแถวด้วยค่า 1 ครั้งต่อๆ ไปจะบวก 1:

```sql
INSERT INTO product_view (product_id, views) VALUES (1, 1)
ON CONFLICT (product_id) DO UPDATE SET views = views + 1;
INSERT INTO product_view (product_id, views) VALUES (1, 1)
ON CONFLICT (product_id) DO UPDATE SET views = views + 1;
INSERT INTO product_view (product_id, views) VALUES (5, 1)
ON CONFLICT (product_id) DO UPDATE SET views = views + 1;
INSERT INTO product_view (product_id, views) VALUES (1, 1)
ON CONFLICT (product_id) DO UPDATE SET views = views + 1;
SELECT * FROM product_view;
```

สินค้าเลข 1 ถูกเปิดดู 3 ครั้ง สินค้าเลข 5 ครั้งเดียว

> [!NOTE]
> คอลัมน์ใน `ON CONFLICT (...)` ต้องเป็นคีย์หลัก หรือมีกฎ `UNIQUE` (หรือ unique index บทที่ 25) ไม่อย่างนั้นคำสั่งจะถูกปฏิเสธ ฐานข้อมูลอื่นเขียน upsert ต่างไป (MySQL ใช้ `ON DUPLICATE KEY UPDATE`) ส่วน `ON CONFLICT` ของ SQLite และ phai-sql เหมือนของ PostgreSQL

## RETURNING: ดูว่าการเปลี่ยนได้ผลอะไร

ใส่ `RETURNING` กับรายชื่อคอลัมน์ท้าย `INSERT`, `UPDATE` หรือ `DELETE` คำสั่งจะส่งแถวที่มันเปลี่ยนกลับมาให้ เหมือน `SELECT` เลขของใบสั่งซื้อใหม่จึงได้กลับมาในคำสั่งเดียว ไม่ต้องถาม `last_insert_rowid()` ทีหลัง:

```sql
INSERT INTO orders (customer_id, ordered, status) VALUES (5, '2026-12-01', 'paid')
RETURNING id, customer_id, status;
```

กับ `UPDATE` จะได้แถวหลังแก้แล้ว ขนมอบ (Bakery) ขึ้นราคา 5 บาท:

```sql
UPDATE product SET price = price + 5 WHERE category_id = 2
RETURNING id, name, price;
```

กับ `DELETE` จะได้แถวที่ถูกลบ ได้ดูเป็นครั้งสุดท้ายก่อนจากไป `*` แปลว่าทุกคอลัมน์:

```sql
DELETE FROM product_view WHERE views < 2 RETURNING *;
```

`RETURNING` ใช้กับ upsert ได้ด้วย แสดงแต่ละแถวตามที่เป็นในที่สุด จะเพิ่มใหม่หรือถูกแก้ก็ตาม:

```sql
INSERT INTO product (id, name, category_id, price, stock) VALUES (1, 'Coffee', 1, 55, 30)
ON CONFLICT (id) DO UPDATE SET stock = stock + excluded.stock
RETURNING id, name, stock;
```

> [!TRY]
> 1. เพิ่มหมวดสินค้า `'Bakery'` กับ `'Toys'` โดยให้หมวดที่มีอยู่แล้วถูกข้ามไปโดยไม่มี error แล้วดูว่าเปลี่ยนไปกี่แถว
> 2. ของมาส่ง: สมุด 20 เล่ม (`id` 10, 'Notebook', หมวด 4, 30 บาท) และยางลบ 15 ก้อน (สินค้าใหม่ `id` 14, 'Eraser', หมวด 4, 10 บาท) ของที่มีอยู่ให้บวกจำนวน ของที่ยังไม่มีให้เพิ่มใหม่
> 3. ขึ้นราคาสินค้าทุกชิ้นที่ราคาต่ำกว่า 20 บาทอีก 2 บาท และให้ได้ชื่อกับราคาใหม่ของแต่ละชิ้นกลับมา

```sql answer
INSERT INTO category (name) VALUES ('Bakery'), ('Toys') ON CONFLICT (name) DO NOTHING;
SELECT changes();
INSERT INTO product (id, name, category_id, price, stock) VALUES
  (10, 'Notebook', 4, 30, 20),
  (14, 'Eraser',   4, 10, 15)
ON CONFLICT (id) DO UPDATE SET stock = stock + excluded.stock
RETURNING id, name, stock;
UPDATE product SET price = price + 2 WHERE price < 20 RETURNING name, price;
```
