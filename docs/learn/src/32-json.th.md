# JSON ในคอลัมน์

:: เก็บรายละเอียดที่แต่ละแถวไม่เหมือนกันเป็นข้อความ JSON แล้วอ่าน ค้นหา สร้าง และแก้มันด้วย SQL

## ทำไมต้องมี JSON ในฐานข้อมูล

สินค้าของเราไม่เหมือนกันเลย กาแฟมีแหล่งปลูกและขนาดแก้ว ครัวซองต์มีสารก่อภูมิแพ้และอายุการเก็บ สมุดมีจำนวนหน้า ถ้าจะเพิ่มคอลัมน์ให้ `product` สำหรับรายละเอียดทุกแบบของสินค้าทุกชนิด ตารางจะกว้างมาก และส่วนใหญ่เป็น `NULL`

ทางหนึ่งคือเก็บรายละเอียดเหล่านั้นเป็น **JSON** ซึ่งเป็นรูปแบบข้อความที่โปรแกรมบนเว็บใช้ส่งข้อมูลกัน `{"key": value, ...}` คือออบเจกต์ (object) `[a, b, c]` คืออาร์เรย์ (array) สำหรับ SQLite แล้ว JSON ก็คือข้อความในคอลัมน์ `TEXT` ธรรมดา แต่ฟังก์ชัน `json_...` อ่านเข้าไปข้างในได้

มาสร้างตารางของเราเอง เก็บรายละเอียดของสินค้าบางชิ้น ชิ้นละแถว `CHECK (json_valid(info))` ทำให้ใส่ได้แต่ JSON ที่ถูกต้อง (เดี๋ยวจะเล่าต่อ):

```sql
CREATE TABLE product_detail (
  product_id INTEGER PRIMARY KEY REFERENCES product(id),
  info       TEXT NOT NULL CHECK (json_valid(info))
);

INSERT INTO product_detail (product_id, info) VALUES
  (1,  '{"origin": "Chiang Rai", "roast": "medium", "sizes": ["S", "M", "L"], "hot": true}'),
  (2,  '{"origin": "Chiang Mai", "sizes": ["M", "L"], "hot": false}'),
  (4,  '{"allergens": ["wheat", "milk", "egg"], "shelf_days": 2}'),
  (6,  '{"allergens": ["milk", "egg"], "shelf_days": 4}'),
  (9,  '{"origin": "Ranong", "allergens": ["nuts"], "weight_g": 200}'),
  (10, '{"pages": 80, "color": "blue"}');

SELECT * FROM product_detail;
```

## json_valid() และ json()

`json_valid(x)` ให้ 1 ถ้า `x` เป็น JSON ที่ถูกต้อง ให้ 0 ถ้าไม่ใช่ JSON เข้มงวดมาก ชื่อ key ต้องอยู่ในเครื่องหมายคำพูดคู่ `{a: 1}` จึงไม่ใช่ JSON และคำเปล่าๆ ก็ไม่ใช่:

```sql
SELECT json_valid('{"a": 1}'), json_valid('[1, 2, 3]'), json_valid('{a: 1}'), json_valid('hello');
```

ตารางของเราจึงมี `CHECK (json_valid(info))` JSON ที่เสียถูกปฏิเสธตั้งแต่หน้าประตู ไม่ใช่มาเจอเอาอีกหลายเดือนต่อมา:

```sql error
INSERT INTO product_detail (product_id, info) VALUES (3, '{origin: Rayong}');
```

`json(x)` ตรวจ JSON แล้วคืนมาในรูปที่สั้นที่สุด ตัดช่องว่างออก:

```sql
SELECT json(' { "a" : 1 ,  "b" : [ 1 , 2 ] } ');
```

## อ่านค่า: json_extract, -> และ ->>

ตำแหน่งของค่าใน JSON เขียนเป็น **path** `$` คือทั้งเอกสาร `$.origin` คือ key ชื่อ `origin` `$.sizes[0]` คือตัวแรกของอาร์เรย์ `sizes` (อาร์เรย์นับจาก 0) `json_extract(json, path)` ให้ค่าที่ตำแหน่งนั้น:

```sql
SELECT product_id,
       json_extract(info, '$.origin')   AS origin,
       json_extract(info, '$.sizes[0]') AS first_size,
       json_extract(info, '$.sizes')    AS sizes,
       json_extract(info, '$.hot')      AS hot
FROM product_detail
ORDER BY product_id;
```

key ที่ไม่มีให้ `NULL` ไม่ error สินค้าที่ไม่มีแหล่งปลูกจึงได้ `NULL` เฉยๆ `true` กับ `false` ของ JSON ออกมาเป็น 1 กับ 0 ส่วนอาร์เรย์หรือออบเจกต์ออกมาเป็นข้อความ JSON

มีวิธีเขียนที่สั้นกว่าอีกสองแบบ คือลูกศร ซึ่งต่างกันที่สิ่งที่คืนมา:

- `->` คืนค่า **เป็น JSON** เช่น ข้อความ `"Chiang Rai"` ที่มีเครื่องหมายคำพูดติดมาด้วย
- `->>` คืนค่า **เป็นค่าของ SQL** เช่น ข้อความ `Chiang Rai` หรือตัวเลข `200` แบบเดียวกับที่ `json_extract` คืน

หลังลูกศรจะเขียน path เต็ม `'$.origin'` หรือแค่ชื่อ key `'origin'` ก็ได้:

```sql
SELECT product_id,
       info -> '$.origin'  AS arrow,
       info ->> '$.origin' AS double_arrow,
       info -> 'sizes'     AS sizes_json,
       info ->> 'sizes'    AS sizes_text
FROM product_detail
ORDER BY product_id;
```

สังเกตเครื่องหมายคำพูดรอบ `"Chiang Rai"` ในคอลัมน์ของ `->` ส่วนอาร์เรย์และออบเจกต์ ลูกศรทั้งสองให้ข้อความ JSON เหมือนกัน `typeof` ช่วยให้เห็นความต่างชัดๆ `weight_g` ผ่าน `->` เป็นข้อความ ผ่าน `->>` เป็นตัวเลขจริง:

```sql
SELECT typeof(info -> '$.weight_g'), typeof(info ->> '$.weight_g'), typeof(info -> '$.origin'), typeof(info ->> '$.origin')
FROM product_detail WHERE product_id = 9;
```

> [!TIP]
> ใช้ `->>` เมื่อจะเอาค่าไปแสดง เปรียบเทียบ หรือคำนวณ ใช้ `->` เมื่อจะส่ง JSON ส่วนนั้นต่อ เข้าฟังก์ชัน JSON ตัวอื่น หรือออกไปให้โปรแกรมที่อ่าน JSON

## ค้นหาด้วยค่าใน JSON

ค่าใน JSON ใช้ใน `WHERE` ได้เหมือนคอลัมน์ทั่วไป สินค้าที่มีแหล่งปลูก:

```sql
SELECT p.name, d.info ->> 'origin' AS origin
FROM product AS p JOIN product_detail AS d ON d.product_id = p.id
WHERE d.info ->> 'origin' IS NOT NULL
ORDER BY p.name;
```

อะไรเก็บได้ไม่ถึง 3 วัน `->>` ให้ตัวเลข การเปรียบเทียบจึงเป็นการเทียบตัวเลข:

```sql
SELECT p.name, d.info ->> 'shelf_days' AS shelf_days
FROM product AS p JOIN product_detail AS d ON d.product_id = p.id
WHERE d.info ->> 'shelf_days' < 3;
```

> [!WARN]
> เปรียบเทียบด้วย `->>` ไม่ใช่ `->` `info -> 'shelf_days'` คือ *ข้อความ* JSON `2` และใน SQLite ข้อความใดๆ มากกว่าตัวเลขใดๆ เสมอ `info -> 'shelf_days' < 3` จึงไม่มีวันจริง และหาอะไรไม่เจอเลย:

```sql
SELECT count(*) FROM product_detail WHERE info -> 'shelf_days' < 3;
```

## json_each: เปลี่ยนอาร์เรย์เป็นแถว

อาร์เรย์ที่อยู่ในแถวเดียวค้นหายาก `json_each(json)` เปลี่ยนมันเป็นแถว ตัวละแถว มีคอลัมน์ `key` (ตำแหน่ง นับจาก 0) `value` และ `type`:

```sql
SELECT key, value, type FROM json_each('["wheat", "milk", "egg"]');
```

`json_each` ใช้ใน `FROM` เหมือนตาราง ใส่ path เป็นค่าที่สองเพื่อเข้าไปในอาร์เรย์ที่อยู่ในเอกสาร แล้ว JOIN กับแต่ละแถว ได้สินค้าทุกชิ้นกับสารก่อภูมิแพ้แต่ละตัว บรรทัดละตัว:

```sql
SELECT p.name, a.value AS allergen
FROM product AS p
JOIN product_detail AS d ON d.product_id = p.id
JOIN json_each(d.info, '$.allergens') AS a
ORDER BY p.name, a.key;
```

ได้ 6 แถว Croissant มีสารก่อภูมิแพ้ 3 ตัว Cheesecake 2 ตัว Cashew Nuts 1 ตัว สินค้าที่ไม่มี `allergens` ไม่ได้แถวเลย ทีนี้คำถามว่า "สินค้าไหนมีนม" ก็เป็นแค่ `EXISTS` (บทที่ 13) และ `json_array_length` นับจำนวนตัวในอาร์เรย์:

```sql
SELECT p.name, json_array_length(d.info, '$.allergens') AS allergens
FROM product AS p JOIN product_detail AS d ON d.product_id = p.id
WHERE EXISTS (SELECT 1 FROM json_each(d.info, '$.allergens') WHERE value = 'milk')
ORDER BY p.name;
```

ถ้าเป็นออบเจกต์ `json_each` ให้ key ละแถว:

```sql
SELECT key, value FROM json_each('{"pages": 80, "color": "blue"}');
```

## สร้าง JSON จากตาราง

กลับกันบ้าง โปรแกรมและหน้าเว็บมักอยากได้ JSON และ SQL สร้างให้ได้ตรงจากตาราง

`json_object(key, value, key, value, ...)` สร้างออบเจกต์ `json_array(...)` สร้างอาร์เรย์:

```sql
SELECT json_object('id', id, 'name', name, 'price', price) AS product_json
FROM product
WHERE category_id = 1
ORDER BY id;
```

```sql
SELECT json_array(1, 'two', NULL, 4.5), json_array();
```

`json_group_array(x)` เป็นฟังก์ชันรวมแบบเดียวกับ `count` (บทที่ 9) มันเก็บ `x` ของทุกแถวในกลุ่มมารวมเป็นอาร์เรย์เดียว `json_group_object(key, value)` รวมเป็นออบเจกต์เดียว:

```sql
SELECT c.name AS category, json_group_array(p.name) AS products
FROM category AS c JOIN product AS p ON p.category_id = c.id
GROUP BY c.id
ORDER BY c.id;
```

```sql
SELECT json_group_object(name, price) AS prices
FROM product
WHERE category_id = 2;
```

ซ้อนกันได้ด้วย JSON ที่ฟังก์ชัน JSON ตัวหนึ่งสร้าง เข้าไปในอีกตัวเป็น JSON ไม่ใช่ข้อความในเครื่องหมายคำพูด นี่คือเอกสารเดียวของทั้งหมวด มีสินค้าอยู่ข้างใน:

```sql
SELECT json_object(
         'category', c.name,
         'products', json_group_array(json_object('name', p.name, 'price', p.price))
       ) AS doc
FROM category AS c JOIN product AS p ON p.category_id = c.id
WHERE c.id = 4
GROUP BY c.id;
```

## แก้ JSON: json_set, json_insert, json_replace, json_remove

สี่ฟังก์ชันนี้รับ JSON กับ path แล้วคืน JSON **ตัวใหม่** มันไม่ได้แก้อะไรในตารางเอง ต่างกันที่ทำอะไรเมื่อมี key นั้นอยู่แล้วหรือยังไม่มี:

| ฟังก์ชัน | มี key อยู่แล้ว | ยังไม่มี key |
|---|---|---|
| `json_set` | แก้ค่า | เพิ่มเข้าไป |
| `json_insert` | ไม่แตะ | เพิ่มเข้าไป |
| `json_replace` | แก้ค่า | ไม่เพิ่ม |
| `json_remove` | ลบออก | ไม่ทำอะไร |

ลองทุกตัว โดยมี `a` อยู่แล้ว และยังไม่มี `b`:

```sql
SELECT json_set('{"a": 1}', '$.a', 9, '$.b', 2)     AS json_set,
       json_insert('{"a": 1}', '$.a', 9, '$.b', 2)  AS json_insert,
       json_replace('{"a": 1}', '$.a', 9, '$.b', 2) AS json_replace,
       json_remove('{"a": 1, "b": 2}', '$.b')       AS json_remove;
```

จะแก้ JSON ในตาราง ก็เอาผลไปใส่คืนด้วย `UPDATE` กาแฟเปลี่ยนเป็นคั่วเข้มและเพิ่มขนาด XL (`[#]` แปลว่า "ต่อจากตัวสุดท้าย" จึงเป็นการเพิ่มท้ายอาร์เรย์) ส่วนชาเขียวเอา `hot` ออก:

```sql
UPDATE product_detail
SET info = json_set(info, '$.roast', 'dark', '$.sizes[#]', 'XL')
WHERE product_id = 1;

UPDATE product_detail
SET info = json_remove(info, '$.hot')
WHERE product_id = 2;

SELECT product_id, info FROM product_detail WHERE product_id IN (1, 2);
```

JSON ที่ได้คืนมาอยู่ในรูปสั้น ไม่มีช่องว่างที่เราพิมพ์ไว้

> [!TIP]
> JSON เหมาะกับรายละเอียดที่แต่ละแถวไม่เหมือนกัน และไม่ค่อยได้ใช้ค้นหา อะไรที่ทุกแถวมี และใช้ JOIN เรียง หรือค้นบ่อย (ราคา หมวด วันที่) ควรเป็นคอลัมน์ธรรมดา ซึ่งมีชนิดข้อมูล constraint foreign key และ index คอยดูแล

> [!TRY]
> 1. แสดงชื่อและแหล่งปลูกของสินค้าทุกชิ้นที่มีแหล่งปลูก เรียงตามแหล่งปลูก
> 2. ตอนนี้ Croissant (id 4) เก็บได้ 3 วัน แก้ `shelf_days` ใน `product_detail` แล้วแสดง JSON ของมัน
> 3. สร้างอาร์เรย์ JSON อาร์เรย์เดียว ที่มีชื่อของสินค้าที่หมดสต็อก (`stock = 0`)
> 4. แสดงสินค้าที่มี `allergens` พร้อมจำนวนสารก่อภูมิแพ้ จากมากไปน้อย

```sql answer
SELECT p.name, d.info ->> 'origin' AS origin
FROM product AS p JOIN product_detail AS d ON d.product_id = p.id
WHERE d.info ->> 'origin' IS NOT NULL
ORDER BY origin;

UPDATE product_detail SET info = json_set(info, '$.shelf_days', 3) WHERE product_id = 4;
SELECT info FROM product_detail WHERE product_id = 4;

SELECT json_group_array(name) AS out_of_stock FROM product WHERE stock = 0;

SELECT p.name, json_array_length(d.info, '$.allergens') AS allergens
FROM product AS p JOIN product_detail AS d ON d.product_id = p.id
WHERE d.info -> 'allergens' IS NOT NULL
ORDER BY allergens DESC, p.name;
```
