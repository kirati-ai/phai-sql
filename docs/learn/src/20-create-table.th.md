# CREATE TABLE: สร้างตาราง

:: ที่ผ่านมาตารางของร้านมีอยู่แล้ว บทนี้เราจะสร้างตารางใหม่เอง กำหนดคอลัมน์ ชนิดข้อมูลของแต่ละคอลัมน์ และดูว่า SQLite ทำอะไรกับชนิดข้อมูลนั้นจริงๆ

## สร้างตาราง

`CREATE TABLE` สร้างตารางใหม่ที่ยังว่างอยู่ เขียนชื่อตาราง แล้วในวงเล็บคือคอลัมน์แต่ละตัวพร้อมชนิดข้อมูล (type) คั่นด้วยจุลภาค ร้านอยากเก็บรายชื่อผู้ขายส่ง (supplier):

```sql
CREATE TABLE supplier (
  id    INTEGER PRIMARY KEY,
  name  TEXT NOT NULL,
  city  TEXT,
  phone TEXT
);
```

คำที่ตามหลังชนิดข้อมูล (`PRIMARY KEY`, `NOT NULL`) คือกฎ ซึ่งเป็นเรื่องของบทที่ 21 ตารางใหม่ว่างเปล่าจนกว่าเราจะเพิ่มแถว:

```sql
INSERT INTO supplier (name, city, phone) VALUES
  ('Doi Coffee Co.', 'Chiang Mai', '053-111-222'),
  ('Bangkok Paper',  'Bangkok',    '02-333-4444');
SELECT * FROM supplier;
```

## ชนิดข้อมูล และสิ่งที่ SQLite ทำกับมัน

ค่าทุกค่าใน SQLite เป็นหนึ่งในห้าชนิด ฟังก์ชัน `typeof()` บอกว่าเป็นชนิดไหน:

```sql
SELECT typeof(42), typeof(4.2), typeof('42'), typeof(NULL), typeof(x'CAFE');
```

`integer` (จำนวนเต็ม) `real` (จำนวนที่มีทศนิยม) `text` (ข้อความ) `null` (ไม่มีค่า) และ `blob` (ไบต์ดิบ เช่น ข้อมูลรูปภาพ)

ตรงนี้ SQLite ต่างจากฐานข้อมูลส่วนใหญ่ **ชนิดของคอลัมน์เป็นแค่ความชอบ ไม่ใช่กฎ** เรียกว่า **affinity** ของคอลัมน์ ฐานข้อมูลจะพยายามแปลงค่าให้เป็นชนิดของคอลัมน์ถ้าแปลงแล้วไม่เสียอะไร ถ้าแปลงไม่ได้ก็เก็บไว้ตามที่ได้มา ลองดูกับตารางเล็กๆ:

```sql
CREATE TABLE trial (
  n INTEGER,
  t TEXT
);
INSERT INTO trial (n, t) VALUES ('42', 42), ('abc', 7.5), (3.0, NULL);
SELECT n, typeof(n), t, typeof(t) FROM trial;
```

- `'42'` ลงคอลัมน์ `INTEGER` แล้วกลายเป็นตัวเลข 42 ส่วน `3.0` กลายเป็น 3 เพราะไม่เสียอะไรเลย
- `'abc'` เป็นตัวเลขไม่ได้ จึงยังเป็นข้อความ ทั้งที่อยู่ในคอลัมน์ `INTEGER`
- ในคอลัมน์ `TEXT` ตัวเลข 42 และ 7.5 กลายเป็นข้อความ `'42'` และ `'7.5'` ส่วน `NULL` เป็น `NULL` ไม่ว่าอยู่คอลัมน์ไหน

`price` ของร้านเป็น `REAL` ราคา 55 ที่ `practice.sql` ให้กาแฟ จึงถูกเก็บเป็น `55.0`:

```sql
SELECT name, price, typeof(price) FROM product WHERE id = 1;
```

SQLite อ่านชื่อชนิดข้อมูล แล้วตัดสิน affinity ตามกฎเหล่านี้ ตามลำดับ:

| ชื่อชนิดมีคำว่า | affinity | ตัวอย่าง |
|---|---|---|
| `INT` | INTEGER | `INTEGER`, `INT`, `BIGINT` |
| `CHAR`, `CLOB` หรือ `TEXT` | TEXT | `TEXT`, `VARCHAR(50)` |
| `BLOB` หรือไม่ได้เขียนชนิด | BLOB (เก็บตามที่ได้มา) | `BLOB` |
| `REAL`, `FLOA` หรือ `DOUB` | REAL | `REAL`, `DOUBLE` |
| อย่างอื่นทั้งหมด | NUMERIC | `NUMERIC`, `DECIMAL(10,2)`, `DATE` |

> [!WARN]
> สำหรับ SQLite `VARCHAR(5)` ก็คือ `TEXT` เลข 5 ไม่ถูกตรวจ ข้อความยาวเท่าไรก็ใส่ได้ และไม่มีชนิดวันที่ด้วย ร้านของเราเก็บวันที่เป็นข้อความแบบ `'2026-12-01'` (บทที่ 8) ถ้าต้องการบังคับความยาวหรือชนิดจริงๆ ให้เขียนเป็นกฎ (`CHECK` บทที่ 21) หรือใช้ตาราง `STRICT` (หัวข้อถัดไป)

## ตาราง STRICT: ชนิดข้อมูลที่บังคับจริง

เขียน `STRICT` หลังวงเล็บปิด ชนิดข้อมูลจะกลายเป็นกฎ คอลัมน์ของตาราง `STRICT` ใช้ได้แค่ `INTEGER` (หรือ `INT`), `REAL`, `TEXT`, `BLOB` หรือ `ANY`:

```sql
CREATE TABLE stock_count (
  product_id INTEGER NOT NULL,
  counted    TEXT NOT NULL,
  qty        INTEGER NOT NULL
) STRICT;
INSERT INTO stock_count (product_id, counted, qty) VALUES (1, '2026-12-01', 118);
```

ค่าที่เป็นชนิดของคอลัมน์ไม่ได้จะถูกปฏิเสธ แทนที่จะหลุดเข้าไปเงียบๆ:

```sql error
INSERT INTO stock_count (product_id, counted, qty) VALUES (1, '2026-12-02', 'many');
```

ค่าที่แปลงเป็นชนิดนั้นได้โดยไม่เสียอะไร ยังรับและแปลงให้ `'120'` ลง `qty` เป็นตัวเลข 120:

```sql
INSERT INTO stock_count (product_id, counted, qty) VALUES (1, '2026-12-02', '120');
SELECT qty, typeof(qty) FROM stock_count;
```

> [!TIP]
> ตารางใหม่ใช้ `STRICT` เป็นนิสัยที่ดี โปรแกรมเขียนผิดจะเห็นเป็น error ในวันที่ผิด ไม่ใช่เห็นข้อมูลแปลกๆ อีกหลายเดือนต่อมา ตาราง `STRICT` ที่ phai-sql สร้าง เปิดใน SQLite (รุ่น 3.37 ขึ้นไป) ก็ได้กฎเดียวกัน

## IF NOT EXISTS และ DROP TABLE

สร้างตารางด้วยชื่อที่มีอยู่แล้วจะเกิด error:

```sql error
CREATE TABLE supplier (id INTEGER PRIMARY KEY, name TEXT);
```

`IF NOT EXISTS` แปลว่า "สร้างเฉพาะเมื่อยังไม่มี" และไม่มี error เหมาะกับส่วนเตรียมฐานข้อมูลของโปรแกรมที่รันทุกครั้งที่เปิดโปรแกรม:

```sql
CREATE TABLE IF NOT EXISTS supplier (id INTEGER PRIMARY KEY, name TEXT);
SELECT count(*) FROM supplier;
```

ไม่มีอะไรเปลี่ยน ตารางยังอยู่กับผู้ขายส่ง 2 รายเหมือนเดิม (และคอลัมน์ก็ยังเป็นของตารางแรก ไม่ใช่ตามคำสั่งนี้)

`DROP TABLE` ลบตารางทิ้งพร้อมทุกแถวในนั้น:

```sql
DROP TABLE trial;
```

ลบซ้ำอีกครั้งจะเกิด error เพราะไม่มีตารางนั้นแล้ว `IF EXISTS` ทำให้เงียบได้:

```sql error
DROP TABLE trial;
```

```sql
DROP TABLE IF EXISTS trial;
```

เมื่อเปิด foreign key อยู่ ตารางที่ยังมีแถวอื่นอ้างถึงจะลบไม่ได้ สินค้าอ้างถึงหมวดสินค้าของมัน ดังนั้น:

```sql error
DROP TABLE category;
```

> [!WARN]
> `DROP TABLE` ไม่ถามซ้ำและย้อนกลับไม่ได้ (ยกเว้นทำใน transaction บทที่ 19) ก่อนลบให้แน่ใจว่าเป็นตารางที่ตั้งใจ และไม่มีใครต้องใช้ข้อมูลในนั้นแล้ว

## CREATE TABLE ... AS SELECT

`CREATE TABLE ชื่อ AS SELECT ...` สร้างตารางจากผลลัพธ์ คอลัมน์ของ `SELECT` กลายเป็นคอลัมน์ของตาราง และแถวถูกคัดลอกเข้าไป ลองทำรายการเครื่องดื่ม:

```sql
CREATE TABLE drink_price AS
SELECT id, name, price FROM product WHERE category_id = 1;
SELECT * FROM drink_price;
```

มันคัดลอกข้อมูล **แต่ไม่คัดลอกกฎ** ตารางใหม่ไม่มี `PRIMARY KEY` ไม่มี `NOT NULL` ไม่มี `DEFAULT` ฐานข้อมูลเก็บคำสั่ง `CREATE TABLE` ของทุกตารางไว้ใน `sqlite_schema` ดูได้ว่าสร้างอะไรขึ้นมาจริงๆ:

```sql
SELECT sql FROM sqlite_schema WHERE name = 'drink_price';
```

จึงเหมาะกับการคัดลอกเร็วๆ หรือเก็บภาพข้อมูลไว้ (อย่างที่บทที่ 17 ทำก่อน `UPDATE` ที่ไม่มี `WHERE`) ส่วนตารางที่จะใช้จริง ให้เขียน `CREATE TABLE` พร้อมกฎให้ครบ แล้วเติมข้อมูลด้วย `INSERT ... SELECT` (บทที่ 16)

## ตั้งชื่อตารางและคอลัมน์

- **ตัวพิมพ์เล็ก คั่นคำด้วย `_`** เช่น `order_item`, `category_id` ชื่อไม่สนตัวพิมพ์เล็กใหญ่ `Product` กับ `product` คือตารางเดียวกัน ใช้ตัวเล็กทั้งหมดอ่านง่ายที่สุด
- **ใช้แบบเดียวกันทั้งหมด** ร้านนี้ตั้งชื่อตารางเป็นเอกพจน์ (`product`, `customer`) และคอลัมน์ที่ชี้ไปตารางอื่นชื่อ `<ตาราง>_id` เลือกแบบหนึ่งแล้วใช้ให้ตลอด
- **อย่าใช้คำของ SQL เอง** `order` เป็นคำหนึ่ง (`ORDER BY`) ตารางของร้านจึงชื่อ `orders`:

```sql error
CREATE TABLE order (id INTEGER PRIMARY KEY);
```

- **ไม่มีช่องว่าง ไม่มีเครื่องหมาย และใช้อักษรอังกฤษ** ชื่อที่มีช่องว่างหรือชื่อภาษาไทยใช้ได้ก็ต่อเมื่ออยู่ในเครื่องหมายคำพูดคู่ (`"ลูกค้า"`) ทุกครั้งที่ใช้ ไม่นานก็เหนื่อย เก็บภาษาไทยไว้ในข้อมูล ไม่ใช่ในชื่อ

> [!TRY]
> 1. สร้างตาราง `STRICT` ชื่อ `staff` มี `id INTEGER PRIMARY KEY`, `name TEXT NOT NULL` และ `salary REAL` แล้วเพิ่มพนักงานหนึ่งคน
> 2. เพิ่มพนักงานคนที่สอง โดยเขียนเงินเดือนเป็นข้อความ `'18000'` แล้วดูด้วย `typeof()` ว่าถูกเก็บเป็นอะไร
> 3. สร้างตาราง `cheap_product` จากสินค้าที่ราคาต่ำกว่า 30 บาท (ชื่อและราคา) ดูข้อมูล แล้วลบตารางทิ้ง โดยให้สั่งลบสองครั้งก็ไม่เกิด error

```sql answer
CREATE TABLE staff (id INTEGER PRIMARY KEY, name TEXT NOT NULL, salary REAL) STRICT;
INSERT INTO staff (name, salary) VALUES ('Suda', 15000);
SELECT * FROM staff;
INSERT INTO staff (name, salary) VALUES ('Krit', '18000');
SELECT name, salary, typeof(salary) FROM staff;
CREATE TABLE cheap_product AS SELECT name, price FROM product WHERE price < 30;
SELECT * FROM cheap_product;
DROP TABLE IF EXISTS cheap_product;
DROP TABLE IF EXISTS cheap_product;
```
