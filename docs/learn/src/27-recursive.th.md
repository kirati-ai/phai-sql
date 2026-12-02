# WITH RECURSIVE: ขั้นที่เรียกใช้ตัวเอง

:: นับเลข สร้างวันที่ต่อกันเป็นชุด และเดินไปตามต้นไม้ ด้วย CTE ที่ป้อนแถวของตัวเองกลับเข้าไปใหม่ และวิธีทำให้แน่ใจว่ามันหยุด

## นับจาก 1 ถึง 10

บทที่แล้ว แต่ละขั้นของ `WITH` ใช้ขั้นก่อนหน้า ส่วน `WITH RECURSIVE` ให้ขั้นหนึ่งใช้ **ตัวเอง** ได้ (การเรียกซ้ำ หรือ recursion) มันเริ่มจากแถวชุดแรก แล้วจากแต่ละแถวใหม่ก็สร้างแถวถัดไป ตัวอย่างที่เล็กที่สุดคือนับจาก 1 ถึง 10 โดยไม่ใช้ตารางเลย:

```sql
WITH RECURSIVE n(x) AS (
  SELECT 1
  UNION ALL
  SELECT x + 1 FROM n WHERE x < 10
)
SELECT x FROM n;
```

CTE แบบเรียกซ้ำมีสองส่วนเสมอ เชื่อมด้วย `UNION ALL`:

- **ส่วนเริ่มต้น** (ก่อน `UNION ALL`) คือ `SELECT 1` รันครั้งเดียว ได้แถวชุดแรก
- **ส่วนเรียกซ้ำ** (หลัง `UNION ALL`) คือ `SELECT x + 1 FROM n WHERE x < 10` มันเอ่ยชื่อ CTE ของตัวเอง (`FROM n`) และสร้างแถวใหม่จากแถวที่สร้างไว้แล้ว

## มันทำงานอย่างไร ทีละขั้น

ฐานข้อมูลมีคิว (queue) ของแถวที่รอใช้:

1. รันส่วนเริ่มต้น ได้ `1` ใส่ในผลลัพธ์และในคิว
2. หยิบแถวแรกออกจากคิว (`x = 1`) แล้วรันส่วนเรียกซ้ำ โดยให้ `n` มีแค่แถวนั้นแถวเดียว ได้ `2` ใส่ในผลลัพธ์และในคิว
3. หยิบ `2` ออกมา รันส่วนเรียกซ้ำ ได้ `3` ทำแบบนี้ไปเรื่อยๆ
4. เมื่อ `x = 10` เงื่อนไข `WHERE x < 10` เป็นเท็จ ส่วนเรียกซ้ำจึงไม่ให้อะไรเลย ไม่มีแถวใหม่เข้าคิว
5. คิวว่าง CTE จบ ได้ 10 แถวที่สร้างไว้

| แถวที่หยิบ | ส่วนเรียกซ้ำให้ | คิวหลังจากนั้น |
|---|---|---|
| (เริ่มต้น) | 1 | 1 |
| 1 | 2 | 2 |
| 2 | 3 | 3 |
| ... | ... | ... |
| 9 | 10 | 10 |
| 10 | ไม่มี (`10 < 10` เป็นเท็จ) | ว่าง หยุด |

ส่วนเรียกซ้ำเห็น **แค่แถวที่เพิ่งหยิบมา** ไม่ได้เห็นทุกแถวที่สร้างมาแล้ว แถวหนึ่งจึงต้องพกสิ่งที่ต้องใช้ติดตัวไปเอง ในคอลัมน์เพิ่ม ตัวอย่างนี้ทุกแถวพกยอดสะสมไปด้วย แถวสุดท้ายจึงมีค่า 1 + 2 + ... + 10:

```sql
WITH RECURSIVE n(x, total) AS (
  SELECT 1, 1
  UNION ALL
  SELECT x + 1, total + x + 1 FROM n WHERE x < 10
)
SELECT x, total FROM n;
```

## วันที่ต่อกันเป็นชุด

การนับเลขมีประโยชน์ตอนอยากได้ **แถวที่ไม่มีอยู่ในตารางไหนเลย** งานที่เจอบ่อยคือรายงานที่มีหนึ่งแถวต่อทุกวัน รวมวันที่ไม่มีใบสั่งซื้อด้วย `GROUP BY` บน `orders` ให้วันเหล่านั้นไม่ได้ เพราะมันรู้จักแค่วันที่มีใบสั่งซื้อ จึงต้องสร้างวันขึ้นมาก่อน แล้วค่อย JOIN ใบสั่งซื้อเข้าไป:

```sql
WITH RECURSIVE day(d) AS (
  SELECT '2026-11-01'
  UNION ALL
  SELECT date(d, '+1 day') FROM day WHERE d < '2026-11-10'
)
SELECT day.d, COUNT(o.id) AS orders
FROM day LEFT JOIN orders AS o ON o.ordered = day.d
GROUP BY day.d
ORDER BY day.d;
```

ได้ 10 วันครบทุกวัน วันที่ 2 มี 1 ใบ วันที่ 5 มี 1 ใบ อีกแปดวันเป็น 0 `date(d, '+1 day')` (บทที่ 8) ทำหน้าที่นับ ถ้าใช้ `'+7 days'` หรือ `'+1 month'` ก็ได้เป็นสัปดาห์หรือเดือนด้วยวิธีเดียวกัน

> [!TIP]
> SQLite ไม่มี `generate_series()` และ phai-sql ก็ไม่มี CTE แบบเรียกซ้ำอย่างข้างบนคือวิธีสร้างชุดตัวเลขหรือวันที่

## ต้นไม้: พนักงานของร้าน

ที่ที่การเรียกซ้ำเก่งจริงๆ คือ **ต้นไม้** (tree) คือแถวที่ชี้ไปหาแถวอื่นในตารางเดียวกัน พนักงานของร้าน แต่ละคนมีหัวหน้า (`boss_id` ชี้กลับเข้ามาในตารางเดียวกัน เจ้าของร้านไม่มีหัวหน้า):

```sql
CREATE TABLE staff (
  id      INTEGER PRIMARY KEY,
  name    TEXT NOT NULL,
  role    TEXT NOT NULL,
  boss_id INTEGER REFERENCES staff(id)
);
INSERT INTO staff VALUES
  (1, 'Pranee', 'owner', NULL),
  (2, 'Dao', 'shop manager', 1),
  (3, 'Ton', 'stock keeper', 1),
  (4, 'Nok', 'cashier', 2),
  (5, 'Beam', 'barista', 2),
  (6, 'Mew', 'trainee barista', 5),
  (7, 'Golf', 'driver', 3);
```

การ `JOIN` ตาราง `staff` กับตัวเองหาหัวหน้าของแต่ละคนได้ทีละหนึ่งชั้น แต่ต้นไม้มีกี่ชั้น อาจจะสองชั้นหรือยี่สิบชั้น คำสั่งที่ JOIN จำนวนครั้งตายตัวรู้ไม่ได้ CTE แบบเรียกซ้ำลงไปได้ลึกเท่าที่ต้นไม้มี เริ่มจากเจ้าของร้าน (ไม่มีหัวหน้า) แล้วส่วนเรียกซ้ำหาคนที่หัวหน้าคือแถวที่เพิ่งเจอ:

```sql
WITH RECURSIVE tree(id, name, depth, path) AS (
  SELECT id, name, 0, name FROM staff WHERE boss_id IS NULL
  UNION ALL
  SELECT s.id, s.name, t.depth + 1, t.path || ' > ' || s.name
  FROM staff AS s JOIN tree AS t ON s.boss_id = t.id
)
SELECT depth, name, path FROM tree ORDER BY path;
```

แต่ละแถวพกสองอย่างลงไปด้วย `depth` คืออยู่ต่ำกว่าเจ้าของร้านกี่ชั้น (มากกว่าของหัวหน้าหนึ่ง) และ `path` คือสายชื่อจากบนสุด (path ของหัวหน้าต่อด้วยชื่อตัวเอง) เรียงตาม `path` แล้วแต่ละคนจะอยู่ใต้หัวหน้าของตัวเองพอดี เหมือนหัวข้อย่อยในสารบัญ

ถ้าเริ่มจากที่อื่น ก็ได้ต้นไม้บางส่วน ทุกคนที่อยู่ใต้ดาว (id 2) รวมดาวด้วย:

```sql
WITH RECURSIVE team(id, name, role) AS (
  SELECT id, name, role FROM staff WHERE id = 2
  UNION ALL
  SELECT s.id, s.name, s.role
  FROM staff AS s JOIN team AS t ON s.boss_id = t.id
)
SELECT name, role FROM team ORDER BY id;
```

และไต่ต้นไม้ **ขึ้น** ก็ได้ กลับด้าน JOIN แล้วตาม `boss_id` ขึ้นไป หัวหน้าทุกชั้นของมิว ไปจนถึงบนสุด:

```sql
WITH RECURSIVE up(id, name, boss_id, level) AS (
  SELECT id, name, boss_id, 0 FROM staff WHERE name = 'Mew'
  UNION ALL
  SELECT s.id, s.name, s.boss_id, u.level + 1
  FROM staff AS s JOIN up AS u ON s.id = u.boss_id
)
SELECT level, name FROM up ORDER BY level;
```

รูปแบบเดียวกันนี้ใช้ได้กับต้นไม้ทุกแบบ หมวดสินค้าซ้อนหมวด โฟลเดอร์ ชิ้นส่วนของสินค้า การตอบกลับของการตอบกลับ

## หยุดให้ปลอดภัย

CTE แบบเรียกซ้ำหยุดเมื่อส่วนเรียกซ้ำไม่ให้แถวใหม่เท่านั้น ถ้ามันให้แถวใหม่ตลอด ก็ไม่มีวันหยุด คำสั่งจะทำงานไปจนหน่วยความจำหมด มีสองวิธีทำให้แน่ใจว่ามันจบ:

- **เงื่อนไขใน `WHERE` ของส่วนเรียกซ้ำ** อย่างที่ทุกตัวอย่างข้างบนมี `WHERE x < 10`, `WHERE d < '2026-11-10'` ส่วนต้นไม้ใช้จำกัดจำนวนชั้น `WHERE t.depth < 20`
- **`LIMIT` ข้างใน CTE** เป็นตาข่ายกันตก CTE จะหยุดทันทีที่สร้างแถวครบจำนวนนั้น แม้ไม่มีเงื่อนไขอะไรเลย:

```sql
WITH RECURSIVE n(x) AS (
  SELECT 1
  UNION ALL
  SELECT x + 1 FROM n
  LIMIT 5
)
SELECT x FROM n;
```

ต้นไม้ต้องระวังเป็นพิเศษ เพราะข้อมูลเองทำให้เกิดวงวนได้ สมมติมีคนตั้งหัวหน้าของเจ้าของร้านเป็นมิวโดยไม่ตั้งใจ หัวหน้าของมิวคือบีม หัวหน้าของบีมคือดาว ของดาวคือปราณี ของปราณีคือมิว... การไต่ขึ้นจะไม่มีวันจบ การจำกัดจำนวนชั้นทำให้คำสั่งปลอดภัย:

```sql
UPDATE staff SET boss_id = 6 WHERE id = 1;
WITH RECURSIVE up(id, name, boss_id, level) AS (
  SELECT id, name, boss_id, 0 FROM staff WHERE name = 'Mew'
  UNION ALL
  SELECT s.id, s.name, s.boss_id, u.level + 1
  FROM staff AS s JOIN up AS u ON s.id = u.boss_id
  WHERE u.level < 6
)
SELECT level, name FROM up ORDER BY level;
```

ชื่อวนกลับมาซ้ำ (มิวอยู่ทั้งชั้น 0 และชั้น 4) เป็นสัญญาณชัดว่าข้อมูลมีวงวน แก้เจ้าของร้านกลับคืน:

```sql
UPDATE staff SET boss_id = NULL WHERE id = 1;
```

`LIMIT` ที่ `SELECT` ข้างนอกก็หยุด CTE ได้ ถ้า `SELECT` นั้นอ่านแถวจาก CTE ตรงๆ ตามลำดับที่สร้าง ฐานข้อมูลจะสร้างแถวทีละแถว พอได้ครบตามจำนวนก็หยุด:

```sql
WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n)
SELECT x FROM n LIMIT 5;
```

> [!WARN]
> อย่าพึ่ง `LIMIT` ข้างนอกอย่างเดียว ถ้าคำสั่งข้างนอกต้องเห็นทุกแถวก่อนตอบ เช่น มี `ORDER BY`, `count()` หรือ `sum()` ฐานข้อมูลต้องสร้าง CTE ให้ครบก่อน CTE ที่ไม่มีวันจบก็จะทำงานไปไม่หยุด ใส่จุดหยุดไว้ข้างใน CTE (`WHERE` ในส่วนเรียกซ้ำ หรือ `LIMIT` ในวงเล็บ) เป็นนิสัยที่ปลอดภัยที่สุด

> [!TRY]
> 1. สร้างเลขคู่ตั้งแต่ 2 ถึง 20
> 2. สร้างวันแรกของทุกเดือนในปี 2026 (12 แถว) ด้วย `date(d, '+1 month')`
> 3. แสดงหัวหน้าทุกชั้นของกอล์ฟ ตั้งแต่กอล์ฟขึ้นไปถึงบนสุด พร้อมบอกว่าอยู่ชั้นไหน

```sql answer
WITH RECURSIVE even(n) AS (
  SELECT 2
  UNION ALL
  SELECT n + 2 FROM even WHERE n < 20
)
SELECT n FROM even;

WITH RECURSIVE month(d) AS (
  SELECT '2026-01-01'
  UNION ALL
  SELECT date(d, '+1 month') FROM month WHERE d < '2026-12-01'
)
SELECT d FROM month;

WITH RECURSIVE up(id, name, boss_id, level) AS (
  SELECT id, name, boss_id, 0 FROM staff WHERE name = 'Golf'
  UNION ALL
  SELECT s.id, s.name, s.boss_id, u.level + 1
  FROM staff AS s JOIN up AS u ON s.id = u.boss_id
)
SELECT level, name FROM up ORDER BY level;
```
