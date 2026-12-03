# ORDER BY และ LIMIT

:: เรียงแถวตามที่ต้องการ และเอาแค่ไม่กี่แถวแรก ทำอันดับและแบ่งหน้า

## ไม่มี ORDER BY ก็ไม่มีลำดับที่สัญญาไว้

ที่ผ่านมา แถวออกมาตามลำดับ `id` คือลำดับที่ใส่ข้อมูลเข้าไป:

```sql
SELECT name, city FROM customer;
```

นั่นเป็นแค่นิสัยของฐานข้อมูล **ไม่ใช่สัญญา** ตารางคือกองแถวที่ไม่มีลำดับในตัว ฐานข้อมูลส่งแถวให้เราตามลำดับที่มันทำได้เร็วที่สุด และลำดับนั้นอาจเปลี่ยนเมื่อข้อมูลมากขึ้น เมื่อมีดัชนี (index) เพิ่ม หรือเมื่อใช้ฐานข้อมูลโปรแกรมอื่น ถ้าลำดับสำคัญ ต้องบอกด้วย `ORDER BY`

> [!WARN]
> อย่าพึ่งลำดับของแถวจาก `SELECT` ที่ไม่มี `ORDER BY` แม้มันจะดูนิ่งแค่ไหน วันหนึ่งมันอาจเปลี่ยนโดยไม่บอกกล่าว

## ORDER BY: น้อยไปมาก หรือมากไปน้อย

`ORDER BY` เขียนต่อจาก `FROM` (และต่อจาก `WHERE` ถ้ามี) แล้วตามด้วยคอลัมน์ที่จะใช้เรียง สินค้าจากถูกไปแพง:

```sql
SELECT name, price FROM product ORDER BY price;
```

นี่คือเรียง **จากน้อยไปมาก** (`ASC` ascending) ซึ่งเป็นค่าเริ่มต้น ไม่ต้องเขียน `ASC` ก็ได้ ถ้าจะเรียง **จากมากไปน้อย** (descending) ใส่ `DESC`:

```sql
SELECT name, price FROM product ORDER BY price DESC;
```

ข้อความเรียงตามตัวอักษร วันที่แบบ `YYYY-MM-DD` เรียงจากเก่าไปใหม่ ลูกค้าเรียงตามชื่อ และสมาชิกใหม่ล่าสุดก่อน:

```sql
SELECT name, city FROM customer ORDER BY name;
```

```sql
SELECT name, joined FROM customer ORDER BY joined DESC;
```

ถ้ามี `WHERE` ลำดับของส่วนต่างๆ คือ `SELECT` ... `FROM` ... `WHERE` ... `ORDER BY` เลือกแถวก่อน แล้วค่อยเรียง สินค้าที่ยังมีของ เรียงจากเหลือน้อยที่สุด:

```sql
SELECT name, price, stock FROM product WHERE stock > 0 ORDER BY stock;
```

## เรียงหลายคอลัมน์

ลูกค้าหลายคนอยู่เมืองเดียวกัน ถ้าอยากเรียงตามเมือง และในแต่ละเมืองเรียงตามวันที่สมัคร ใหม่สุดก่อน ให้เขียนหลายคอลัมน์คั่นด้วยจุลภาค แต่ละคอลัมน์มี `ASC` หรือ `DESC` ของตัวเอง:

```sql
SELECT name, city, joined FROM customer ORDER BY city, joined DESC;
```

คอลัมน์ที่สองใช้ตัดสินเฉพาะแถวที่คอลัมน์แรกเท่ากัน ลูกค้ากรุงเทพฯ 4 คนมาก่อน (`B` มาก่อนในตัวอักษร) และในกลุ่มนั้น ลลิตา (Lalita) ที่สมัครล่าสุดนำหน้า

สินค้าเรียงตามหมวด และในแต่ละหมวดเรียงจากแพงไปถูก:

```sql
SELECT name, category_id, price FROM product ORDER BY category_id, price DESC;
```

เรื่องหนึ่งที่ควรรู้เวลาเรียงข้อความ: ตัวพิมพ์ใหญ่มาก่อนตัวพิมพ์เล็ก `'Zebra'` เรียงก่อน `'apple'` เพราะในตารางตัวอักษรของคอมพิวเตอร์ ตัวพิมพ์ใหญ่ทุกตัวอยู่ก่อนตัวพิมพ์เล็กทุกตัว ชื่อในร้านเราขึ้นต้นด้วยตัวใหญ่ทั้งหมดจึงไม่เห็นผล แต่ข้อมูลของคุณเองอาจเจอ:

```sql
SELECT 'apple' < 'Banana', 'Zebra' < 'apple';
```

ข้อความภาษาไทยมีเรื่องลำดับของมันเอง อยู่ในบทที่ 33

## เรียงตามการคำนวณ หรือตามชื่อที่ตั้งให้

`ORDER BY` เรียงตามการคำนวณได้ ไม่ต้องเป็นคอลัมน์ เช่น มูลค่าสินค้าคงเหลือ (ราคาคูณจำนวน) มากสุดก่อน:

```sql
SELECT name, price, stock, price * stock FROM product ORDER BY price * stock DESC;
```

เขียนการคำนวณสองรอบมันน่าเบื่อ ตั้งชื่อให้มันด้วย `AS` หลัง `SELECT` แล้วเรียงด้วยชื่อนั้น (บทที่ 7 เล่าเรื่อง `AS` เพิ่ม):

```sql
SELECT name, price * stock AS stock_value FROM product ORDER BY stock_value DESC;
```

เรียงตาม **ตำแหน่ง** ของคอลัมน์ในรายการ `SELECT` ก็ได้ `ORDER BY 2 DESC, 1` คือ "เรียงตามคอลัมน์ที่สองจากมากไปน้อย แล้วตามคอลัมน์แรก" เขียนสั้นดี แต่พังเงียบๆ เมื่อมีคนแก้รายการคอลัมน์ ใช้ชื่อจะปลอดภัยกว่า:

```sql
SELECT name, price FROM product ORDER BY 2 DESC, 1;
```

## NULL ไปอยู่ไหน: NULLS FIRST และ NULLS LAST

ใน SQLite และ Phai SQL `NULL` นับว่าน้อยกว่าทุกค่า จึงมาก่อนเมื่อเรียงน้อยไปมาก และมาท้ายเมื่อเรียงมากไปน้อย ลูกค้า 2 คนที่ไม่มีเบอร์โทรขึ้นนำ:

```sql
SELECT name, phone FROM customer ORDER BY phone;
```

`NULLS LAST` และ `NULLS FIRST` หลังคอลัมน์บอกว่าให้ `NULL` ไปอยู่ตรงไหน ไม่ว่าเรียงทางไหน:

```sql
SELECT name, phone FROM customer ORDER BY phone NULLS LAST;
```

```sql
SELECT name, phone FROM customer ORDER BY phone DESC NULLS FIRST;
```

> [!NOTE]
> ฐานข้อมูลแต่ละตัววาง `NULL` ไม่เหมือนกันเมื่อเราไม่บอก บางตัวไว้ท้ายเมื่อเรียงน้อยไปมาก เขียน `NULLS FIRST` หรือ `NULLS LAST` ไว้ ลำดับจะเหมือนกันทุกที่

## LIMIT และ OFFSET: ไม่กี่แถวแรก และการแบ่งหน้า

`LIMIT n` เก็บแค่ `n` แถวแรกของผลลัพธ์ ใช้คู่กับ `ORDER BY` ก็ได้อันดับ เช่น สินค้าแพงที่สุด 3 ชิ้น:

```sql
SELECT name, price FROM product ORDER BY price DESC LIMIT 3;
```

`LIMIT` ตัด *หลัง* เรียงแล้ว "แพงที่สุด 3 ชิ้น" จึงเป็น 3 ชิ้นที่แพงที่สุดจริงๆ ถ้าไม่มี `ORDER BY`, `LIMIT 3` ได้แค่ "3 แถวไหนก็ได้" ที่มาถึงก่อน

**ค่าเท่ากัน** สินค้าราคา 25 บาทมีสองชิ้น สินค้าถูกที่สุด 2 ชิ้น:

```sql
SELECT name, price FROM product ORDER BY price LIMIT 2;
```

ปากกา (`Pen`) แน่นอนอยู่แล้ว แต่ชิ้นที่สองจะเป็นชิ้นไหนในสองชิ้นที่ราคา 25 ไม่มีใครสัญญา เพราะถ้าดูแค่ราคา สองชิ้นนี้เท่ากัน เพิ่มคอลัมน์ที่ช่วยตัดสิน เช่น ชื่อ แล้วคำตอบจะเหมือนเดิมทุกครั้ง:

```sql
SELECT name, price FROM product ORDER BY price, name LIMIT 2;
```

`OFFSET m` ข้าม `m` แถวแรกไป ใช้ด้วยกันก็ได้ **การแบ่งหน้า** (paging) เว็บที่แสดงสินค้าหน้าละ 4 ชิ้น หน้า 1 ใช้ `LIMIT 4` หน้า 2 ใช้ `LIMIT 4 OFFSET 4` หน้า 3 ใช้ `LIMIT 4 OFFSET 8` สรุปคือหน้าที่ `p` ใช้ `OFFSET (p - 1) * 4`:

```sql
SELECT id, name FROM product ORDER BY id LIMIT 4;
```

```sql
SELECT id, name FROM product ORDER BY id LIMIT 4 OFFSET 4;
```

```sql
SELECT id, name FROM product ORDER BY id LIMIT 4 OFFSET 8;
```

```sql
SELECT id, name FROM product ORDER BY id LIMIT 4 OFFSET 12;
```

ร้านมีสินค้า 12 ชิ้น หน้า 4 จึงว่าง โปรแกรมรู้ได้จากตรงนี้ว่าเลยหน้าสุดท้ายแล้ว

> [!WARN]
> การแบ่งหน้าต้องมี `ORDER BY` ที่ตัดสินค่าเท่ากันได้ทุกคู่ (ในตัวอย่างคือ `id` ซึ่งไม่ซ้ำกันเลย) ถ้าไม่มี แถวหนึ่งอาจโผล่สองหน้า หรือไม่โผล่เลยสักหน้า

> [!TRY]
> 1. แสดงสินค้าที่ถูกที่สุด 5 ชิ้น
> 2. แสดงลูกค้าเรียงตามเมือง และในแต่ละเมืองเรียงตามชื่อ
> 3. แสดงใบสั่งซื้อล่าสุด 3 ใบ
> 4. เรียงสินค้าตามชื่อ แล้วแสดงหน้าที่สอง หน้าละ 4 ชิ้น

```sql answer
SELECT name, price FROM product ORDER BY price, name LIMIT 5;
SELECT name, city FROM customer ORDER BY city, name;
SELECT id, customer_id, ordered FROM orders ORDER BY ordered DESC LIMIT 3;
SELECT name FROM product ORDER BY name LIMIT 4 OFFSET 4;
```
