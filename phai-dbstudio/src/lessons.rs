//! Help > SQL Lessons: SQL taught on a small shop's data, in English and in Thai - a gift to
//! whoever wants to learn. Each lesson explains one idea with an example to run on the practice
//! data, then gives an exercise; Check My Answer runs the learner's SQL and the lesson's answer
//! each on a fresh copy of the practice data and compares what comes out (the rows, or for a
//! change, the data afterwards). The window is lessons_window.rs.
//!
//! The practice data is a phai-sql file of its own (`lessons\practice.phdb` beside the settings),
//! made from [`PRACTICE_SQL`]; Reset Practice Data makes it again.

use std::path::{Path, PathBuf};

use phai_data::{Connection, Grid, Kind};

/// The practice shop: categories, products, customers, their orders and what was in each.
pub const PRACTICE_SQL: &str = r#"
CREATE TABLE category (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);
CREATE TABLE product (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  category_id INTEGER REFERENCES category(id),
  price       REAL NOT NULL,
  stock       INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE customer (
  id     INTEGER PRIMARY KEY,
  name   TEXT NOT NULL,
  city   TEXT,
  phone  TEXT,
  joined TEXT
);
CREATE TABLE orders (
  id          INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customer(id),
  ordered     TEXT NOT NULL,
  status      TEXT NOT NULL
);
CREATE TABLE order_item (
  order_id   INTEGER NOT NULL REFERENCES orders(id),
  product_id INTEGER NOT NULL REFERENCES product(id),
  qty        INTEGER NOT NULL,
  price      REAL NOT NULL,
  PRIMARY KEY (order_id, product_id)
);
INSERT INTO category (id, name) VALUES (1, 'Drinks'), (2, 'Bakery'), (3, 'Snacks'), (4, 'Stationery');
INSERT INTO product (id, name, category_id, price, stock) VALUES
  (1, 'Coffee', 1, 55, 120), (2, 'Green Tea', 1, 45, 80), (3, 'Orange Juice', 1, 40, 0),
  (4, 'Croissant', 2, 35, 30), (5, 'Banana Bread', 2, 60, 12), (6, 'Cheesecake', 2, 120, 8),
  (7, 'Potato Chips', 3, 25, 200), (8, 'Dried Mango', 3, 90, 45), (9, 'Cashew Nuts', 3, 150, 20),
  (10, 'Notebook', 4, 30, 75), (11, 'Pen', 4, 15, 300), (12, 'Highlighter', 4, 25, 0);
INSERT INTO customer (id, name, city, phone, joined) VALUES
  (1, 'Somchai Jaidee', 'Bangkok', '081-234-5678', '2025-01-15'),
  (2, 'Malee Srisuk', 'Chiang Mai', '089-111-2222', '2025-03-02'),
  (3, 'Anan Wongsa', 'Bangkok', NULL, '2025-04-20'),
  (4, 'Pim Chaiya', 'Phuket', '086-555-0101', '2025-06-11'),
  (5, 'Narin Thongdee', 'Khon Kaen', '082-777-8888', '2025-08-30'),
  (6, 'Kanya Boonmee', 'Chiang Mai', '084-246-1357', '2025-10-05'),
  (7, 'Wichai Saelim', 'Bangkok', '083-999-0000', '2026-01-09'),
  (8, 'Siriporn Kaewdee', 'Phuket', NULL, '2026-02-14'),
  (9, 'Tawan Rungruang', 'Khon Kaen', '085-123-4567', '2026-05-21'),
  (10, 'Lalita Meesuk', 'Bangkok', '087-654-3210', '2026-08-03');
INSERT INTO orders (id, customer_id, ordered, status) VALUES
  (1, 1, '2026-09-02', 'paid'), (2, 2, '2026-09-05', 'shipped'), (3, 1, '2026-09-12', 'shipped'),
  (4, 3, '2026-09-20', 'paid'), (5, 4, '2026-10-01', 'cancelled'), (6, 5, '2026-10-03', 'shipped'),
  (7, 2, '2026-10-10', 'paid'), (8, 6, '2026-10-15', 'shipped'), (9, 7, '2026-10-22', 'paid'),
  (10, 1, '2026-10-28', 'paid'), (11, 8, '2026-11-02', 'shipped'), (12, 4, '2026-11-05', 'paid'),
  (13, 6, '2026-11-11', 'paid'), (14, 3, '2026-11-18', 'cancelled'), (15, 7, '2026-11-25', 'paid');
INSERT INTO order_item (order_id, product_id, qty, price) VALUES
  (1, 1, 2, 55), (1, 4, 2, 35),
  (2, 8, 1, 90), (2, 7, 3, 25),
  (3, 6, 1, 120), (3, 1, 1, 55),
  (4, 10, 5, 30), (4, 11, 10, 15),
  (5, 9, 1, 150),
  (6, 2, 4, 45), (6, 5, 1, 60), (6, 7, 2, 25),
  (7, 1, 1, 55), (7, 8, 2, 90),
  (8, 11, 20, 15), (8, 10, 3, 30),
  (9, 6, 2, 120), (9, 4, 4, 35), (9, 1, 2, 55),
  (10, 2, 1, 45),
  (11, 7, 6, 25), (11, 9, 1, 150),
  (12, 5, 2, 60), (12, 1, 1, 55),
  (13, 8, 1, 90),
  (14, 3, 2, 40),
  (15, 10, 10, 30), (15, 11, 5, 15);
"#;

/// How an exercise is checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    /// The rows the learner's query gives are the answer's (in the same order when `ordered`).
    Rows { ordered: bool },
    /// The learner's statements change the data; this query, run afterwards, gives the same rows
    /// as after the answer.
    After(&'static str),
}

/// Words in both languages.
#[derive(Clone, Copy, Debug)]
pub struct Words {
    pub en: &'static str,
    pub th: &'static str,
}

impl Words {
    /// In the language the program shows.
    pub fn now(&self) -> &'static str {
        self.now_in(phai_ui::text::is_thai())
    }

    /// In Thai, or in English.
    pub fn now_in(&self, thai: bool) -> &'static str {
        if thai {
            self.th
        } else {
            self.en
        }
    }
}

const fn w(en: &'static str, th: &'static str) -> Words {
    Words { en, th }
}

pub struct Lesson {
    pub title: Words,
    pub text: Words,
    pub example: &'static str,
    pub exercise: Words,
    pub answer: &'static str,
    pub check: Check,
}

/// The lessons, in the order they are taught.
pub static LESSONS: &[Lesson] = &[
    Lesson {
        title: w("1. SELECT: reading a table", "1. SELECT: อ่านข้อมูลจากตาราง"),
        text: w(
            "A database keeps its data in tables: rows and columns, like a sheet. The practice shop has five: category, product, customer, orders and order_item.\r\n\r\nSELECT reads rows. After SELECT come the columns you want, after FROM the table:\r\n\r\n    SELECT name, city FROM customer;\r\n\r\nSELECT * gives every column. Press Run to try the example below, then change it: try SELECT * FROM product;",
            "ฐานข้อมูลเก็บข้อมูลเป็นตาราง มีแถวและคอลัมน์เหมือนสเปรดชีต ร้านค้าฝึกหัดมี 5 ตาราง: category (หมวดสินค้า), product (สินค้า), customer (ลูกค้า), orders (ใบสั่งซื้อ) และ order_item (รายการในใบสั่งซื้อ)\r\n\r\nSELECT ใช้อ่านแถว หลัง SELECT คือคอลัมน์ที่ต้องการ หลัง FROM คือชื่อตาราง:\r\n\r\n    SELECT name, city FROM customer;\r\n\r\nSELECT * คือเอาทุกคอลัมน์ กด รัน เพื่อลองตัวอย่างข้างล่าง แล้วลองแก้เป็น SELECT * FROM product;",
        ),
        example: "SELECT name, city FROM customer;",
        exercise: w("Show the name and the price of every product.", "แสดงชื่อ (name) และราคา (price) ของสินค้าทุกชิ้น"),
        answer: "SELECT name, price FROM product;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("2. WHERE: choosing rows", "2. WHERE: เลือกเฉพาะแถวที่ต้องการ"),
        text: w(
            "WHERE keeps only the rows that match a condition. Compare with = <> < > <= >=. Words go in single quotes, numbers do not:\r\n\r\n    SELECT name, price FROM product WHERE price > 50;\r\n    SELECT name FROM customer WHERE city = 'Phuket';\r\n\r\n<> means 'not equal'. A word must match exactly: 'bangkok' is not 'Bangkok' with =.",
            "WHERE เก็บไว้เฉพาะแถวที่ตรงเงื่อนไข เปรียบเทียบด้วย = <> < > <= >= ข้อความต้องอยู่ในเครื่องหมาย ' ' ส่วนตัวเลขไม่ต้อง:\r\n\r\n    SELECT name, price FROM product WHERE price > 50;\r\n    SELECT name FROM customer WHERE city = 'Phuket';\r\n\r\n<> แปลว่า 'ไม่เท่ากับ' และการเทียบข้อความด้วย = ต้องตรงทุกตัวอักษร 'bangkok' ไม่เท่ากับ 'Bangkok'",
        ),
        example: "SELECT name, price FROM product WHERE price > 50;",
        exercise: w("Show the name and the phone of the customers who live in Bangkok.", "แสดงชื่อ (name) และเบอร์โทร (phone) ของลูกค้าที่อยู่ 'Bangkok'"),
        answer: "SELECT name, phone FROM customer WHERE city = 'Bangkok';",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("3. AND, OR, IN, BETWEEN", "3. AND, OR, IN, BETWEEN"),
        text: w(
            "Join conditions with AND (both must be true) and OR (one is enough). Brackets decide what goes first.\r\n\r\n    WHERE price BETWEEN 30 AND 60      -- 30 to 60, both ends in\r\n    WHERE category_id IN (1, 3)        -- 1 or 3\r\n    WHERE NOT (stock > 0)              -- the opposite\r\n\r\nThe example finds products from 30 to 60 baht that are in stock.",
            "ต่อเงื่อนไขด้วย AND (ต้องจริงทั้งคู่) และ OR (จริงข้อเดียวก็พอ) ใช้วงเล็บกำหนดว่าอะไรทำก่อน\r\n\r\n    WHERE price BETWEEN 30 AND 60      -- 30 ถึง 60 รวมทั้งสองค่า\r\n    WHERE category_id IN (1, 3)        -- 1 หรือ 3\r\n    WHERE NOT (stock > 0)              -- กลับเงื่อนไข\r\n\r\nตัวอย่างหาสินค้าราคา 30 ถึง 60 บาทที่ยังมีของ",
        ),
        example: "SELECT name, price, stock FROM product\r\nWHERE price BETWEEN 30 AND 60 AND stock > 0;",
        exercise: w("Show the names of the products in category 1 or 3 that cost less than 50.", "แสดงชื่อสินค้าที่อยู่หมวด 1 หรือ 3 (category_id) และราคาต่ำกว่า 50"),
        answer: "SELECT name FROM product WHERE category_id IN (1, 3) AND price < 50;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("4. LIKE and NULL", "4. LIKE และ NULL"),
        text: w(
            "LIKE finds words by a pattern: % is any number of letters, _ is one letter. In SQLite (and phai-sql) LIKE does not mind capitals.\r\n\r\n    WHERE name LIKE 'S%'       -- starts with S\r\n    WHERE name LIKE '%tea%'    -- has 'tea' anywhere\r\n\r\nNULL means 'no value'. Nothing is equal to NULL, not even NULL, so use IS NULL and IS NOT NULL:\r\n\r\n    SELECT name FROM customer WHERE phone IS NULL;",
            "LIKE ค้นข้อความตามรูปแบบ: % แทนตัวอักษรกี่ตัวก็ได้ _ แทนหนึ่งตัว ใน SQLite (และ phai-sql) LIKE ไม่สนตัวพิมพ์เล็กใหญ่\r\n\r\n    WHERE name LIKE 'S%'       -- ขึ้นต้นด้วย S\r\n    WHERE name LIKE '%tea%'    -- มีคำว่า tea อยู่ตรงไหนก็ได้\r\n\r\nNULL คือ 'ไม่มีค่า' ไม่มีอะไรเท่ากับ NULL แม้แต่ NULL เอง จึงต้องใช้ IS NULL และ IS NOT NULL:\r\n\r\n    SELECT name FROM customer WHERE phone IS NULL;",
        ),
        example: "SELECT name, phone FROM customer WHERE phone IS NULL;",
        exercise: w("Show the names of the products whose name has 'an' in it.", "แสดงชื่อสินค้าที่ในชื่อมีตัวอักษร 'an' อยู่"),
        answer: "SELECT name FROM product WHERE name LIKE '%an%';",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("5. ORDER BY and LIMIT", "5. ORDER BY และ LIMIT"),
        text: w(
            "Rows come in no promised order unless you ask. ORDER BY sorts: ASC from small to large (the default), DESC from large to small. LIMIT keeps the first rows only.\r\n\r\n    SELECT name, price FROM product ORDER BY price DESC LIMIT 3;\r\n\r\nSort by several columns: ORDER BY city, name. Dates written as 2026-11-30 sort correctly as words.",
            "ถ้าไม่สั่ง แถวจะออกมาลำดับไหนก็ได้ ORDER BY ใช้เรียง: ASC จากน้อยไปมาก (ค่าเริ่มต้น) DESC จากมากไปน้อย LIMIT เอาแค่แถวแรก ๆ\r\n\r\n    SELECT name, price FROM product ORDER BY price DESC LIMIT 3;\r\n\r\nเรียงหลายคอลัมน์ได้: ORDER BY city, name วันที่ที่เขียนแบบ 2026-11-30 เรียงเป็นข้อความได้ถูกต้อง",
        ),
        example: "SELECT name, price FROM product ORDER BY price DESC LIMIT 3;",
        exercise: w("Show the name and the joined date of the 5 customers who joined last, the newest first.", "แสดงชื่อและวันที่สมัคร (joined) ของลูกค้า 5 คนที่สมัครล่าสุด เรียงคนใหม่สุดก่อน"),
        answer: "SELECT name, joined FROM customer ORDER BY joined DESC LIMIT 5;",
        check: Check::Rows { ordered: true },
    },
    Lesson {
        title: w("6. Calculations and names (AS)", "6. คำนวณและตั้งชื่อคอลัมน์ (AS)"),
        text: w(
            "A column can be a calculation: + - * / and functions such as round(), upper(), lower(), length(). AS gives it a name.\r\n\r\n    SELECT name, price, round(price * 1.07, 2) AS with_vat FROM product;\r\n\r\nWhole numbers divide as whole numbers in SQLite: 7 / 2 is 3, but 7 / 2.0 is 3.5.",
            "คอลัมน์เป็นการคำนวณได้: + - * / และฟังก์ชัน เช่น round(), upper(), lower(), length() ใช้ AS ตั้งชื่อให้มัน\r\n\r\n    SELECT name, price, round(price * 1.07, 2) AS with_vat FROM product;\r\n\r\nใน SQLite จำนวนเต็มหารกันได้จำนวนเต็ม: 7 / 2 ได้ 3 แต่ 7 / 2.0 ได้ 3.5",
        ),
        example: "SELECT name, price, round(price * 1.07, 2) AS with_vat, upper(name) AS shout\r\nFROM product;",
        exercise: w("For every item of order 9, show product_id, qty, price and qty * price as line_total.", "สำหรับทุกรายการของใบสั่งซื้อเลขที่ 9 (order_id = 9) แสดง product_id, qty, price และ qty * price ตั้งชื่อว่า line_total"),
        answer: "SELECT product_id, qty, price, qty * price AS line_total FROM order_item WHERE order_id = 9;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("7. COUNT, SUM, AVG, MIN, MAX", "7. COUNT, SUM, AVG, MIN, MAX"),
        text: w(
            "Aggregate functions turn many rows into one answer:\r\n\r\n    count(*)    how many rows\r\n    sum(x)      the total\r\n    avg(x)      the average\r\n    min(x), max(x)\r\n\r\ncount(phone) counts only the rows where phone is not NULL. Try both: SELECT count(*), count(phone) FROM customer;",
            "ฟังก์ชันรวม (aggregate) ทำให้หลายแถวเหลือคำตอบเดียว:\r\n\r\n    count(*)    นับจำนวนแถว\r\n    sum(x)      ผลรวม\r\n    avg(x)      ค่าเฉลี่ย\r\n    min(x), max(x)  ค่าน้อยสุด มากสุด\r\n\r\ncount(phone) นับเฉพาะแถวที่ phone ไม่เป็น NULL ลองดู: SELECT count(*), count(phone) FROM customer;",
        ),
        example: "SELECT count(*) AS products, min(price) AS cheapest, max(price) AS dearest, round(avg(price), 2) AS average\r\nFROM product;",
        exercise: w("How many items are in stock altogether? (the total of stock over all products)", "สินค้าในสต็อกมีทั้งหมดกี่ชิ้น (ผลรวมของ stock ทุกสินค้า)"),
        answer: "SELECT sum(stock) FROM product;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("8. GROUP BY and HAVING", "8. GROUP BY และ HAVING"),
        text: w(
            "GROUP BY makes one row for each value, and the aggregate works within each group:\r\n\r\n    SELECT city, count(*) AS customers FROM customer GROUP BY city;\r\n\r\nWHERE chooses rows before they are grouped; HAVING chooses groups after:\r\n\r\n    SELECT city, count(*) FROM customer GROUP BY city HAVING count(*) >= 3;",
            "GROUP BY ทำให้ได้หนึ่งแถวต่อหนึ่งค่า และฟังก์ชันรวมคำนวณภายในแต่ละกลุ่ม:\r\n\r\n    SELECT city, count(*) AS customers FROM customer GROUP BY city;\r\n\r\nWHERE เลือกแถวก่อนจัดกลุ่ม ส่วน HAVING เลือกกลุ่มหลังจัดกลุ่มแล้ว:\r\n\r\n    SELECT city, count(*) FROM customer GROUP BY city HAVING count(*) >= 3;",
        ),
        example: "SELECT city, count(*) AS customers\r\nFROM customer\r\nGROUP BY city\r\nORDER BY customers DESC;",
        exercise: w("Show each order_id with its total (the sum of qty * price), only the orders whose total is over 300.", "แสดง order_id แต่ละใบพร้อมยอดรวม (ผลรวมของ qty * price) เฉพาะใบที่ยอดรวมเกิน 300"),
        answer: "SELECT order_id, sum(qty * price) AS total FROM order_item GROUP BY order_id HAVING sum(qty * price) > 300;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("9. JOIN: two tables together", "9. JOIN: รวมสองตาราง"),
        text: w(
            "An order keeps its customer's id, not the name. JOIN puts the rows of two tables side by side where ON is true:\r\n\r\n    SELECT orders.id, customer.name\r\n    FROM orders JOIN customer ON customer.id = orders.customer_id;\r\n\r\nShort names (aliases) save typing: FROM product p JOIN category c ON c.id = p.category_id. A row with no partner on the other side is left out.",
            "ใบสั่งซื้อเก็บแค่รหัสลูกค้า ไม่ได้เก็บชื่อ JOIN นำแถวของสองตารางมาวางคู่กันเมื่อเงื่อนไขหลัง ON เป็นจริง:\r\n\r\n    SELECT orders.id, customer.name\r\n    FROM orders JOIN customer ON customer.id = orders.customer_id;\r\n\r\nใช้ชื่อย่อ (alias) ให้พิมพ์สั้นลง: FROM product p JOIN category c ON c.id = p.category_id แถวที่ไม่มีคู่ในอีกตารางจะไม่ออกมา",
        ),
        example: "SELECT o.id, c.name, o.ordered, o.status\r\nFROM orders o JOIN customer c ON c.id = o.customer_id\r\nORDER BY o.id;",
        exercise: w("Show every product's name with the name of its category.", "แสดงชื่อสินค้าทุกชิ้นคู่กับชื่อหมวดของมัน"),
        answer: "SELECT p.name, c.name FROM product p JOIN category c ON c.id = p.category_id;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("10. LEFT JOIN: keeping rows with no partner", "10. LEFT JOIN: เก็บแถวที่ไม่มีคู่ไว้ด้วย"),
        text: w(
            "LEFT JOIN keeps every row of the table on the left, even with no partner on the right; the right side's columns are NULL then. That is how to find what is missing:\r\n\r\n    SELECT c.name, count(o.id) AS orders\r\n    FROM customer c LEFT JOIN orders o ON o.customer_id = c.id\r\n    GROUP BY c.id;\r\n\r\ncount(o.id) is 0 for a customer with no orders, because o.id is NULL there.",
            "LEFT JOIN เก็บทุกแถวของตารางทางซ้ายไว้ แม้ไม่มีคู่ทางขวา ซึ่งคอลัมน์ทางขวาจะเป็น NULL วิธีนี้ใช้หาสิ่งที่ขาดหาย:\r\n\r\n    SELECT c.name, count(o.id) AS orders\r\n    FROM customer c LEFT JOIN orders o ON o.customer_id = c.id\r\n    GROUP BY c.id;\r\n\r\ncount(o.id) ของลูกค้าที่ไม่เคยสั่งซื้อจะได้ 0 เพราะ o.id เป็น NULL",
        ),
        example: "SELECT c.name, count(o.id) AS orders\r\nFROM customer c LEFT JOIN orders o ON o.customer_id = c.id\r\nGROUP BY c.id\r\nORDER BY orders DESC, c.name;",
        exercise: w("Show the names of the customers who have never ordered.", "แสดงชื่อลูกค้าที่ไม่เคยสั่งซื้อเลย"),
        answer: "SELECT c.name FROM customer c LEFT JOIN orders o ON o.customer_id = c.id WHERE o.id IS NULL;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("11. Subqueries", "11. Subquery (คิวรีซ้อน)"),
        text: w(
            "A query in brackets can be a value or a list inside another query:\r\n\r\n    SELECT name, price FROM product\r\n    WHERE price > (SELECT avg(price) FROM product);\r\n\r\n    SELECT name FROM customer\r\n    WHERE id IN (SELECT customer_id FROM orders WHERE status = 'cancelled');\r\n\r\nNOT IN keeps what is not in the list.",
            "คิวรีในวงเล็บใช้เป็นค่าเดียว หรือเป็นรายการในอีกคิวรีได้:\r\n\r\n    SELECT name, price FROM product\r\n    WHERE price > (SELECT avg(price) FROM product);\r\n\r\n    SELECT name FROM customer\r\n    WHERE id IN (SELECT customer_id FROM orders WHERE status = 'cancelled');\r\n\r\nNOT IN คือเอาเฉพาะที่ไม่อยู่ในรายการ",
        ),
        example: "SELECT name, price FROM product\r\nWHERE price > (SELECT avg(price) FROM product)\r\nORDER BY price;",
        exercise: w("Show the names of the products that have never been ordered.", "แสดงชื่อสินค้าที่ไม่เคยมีใครสั่งเลย"),
        answer: "SELECT name FROM product WHERE id NOT IN (SELECT product_id FROM order_item);",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("12. CASE: choosing a value", "12. CASE: เลือกค่าตามเงื่อนไข"),
        text: w(
            "CASE gives a value by conditions, tried from the top; ELSE is for the rest:\r\n\r\n    CASE WHEN stock = 0 THEN 'out of stock'\r\n         WHEN stock < 20 THEN 'low'\r\n         ELSE 'ok' END\r\n\r\nIt works anywhere a value does: in SELECT, ORDER BY, even inside sum().",
            "CASE ให้ค่าตามเงื่อนไข ตรวจจากบนลงล่าง ELSE ใช้กับกรณีที่เหลือ:\r\n\r\n    CASE WHEN stock = 0 THEN 'out of stock'\r\n         WHEN stock < 20 THEN 'low'\r\n         ELSE 'ok' END\r\n\r\nใช้ได้ทุกที่ที่ใช้ค่าได้: ใน SELECT, ORDER BY หรือแม้แต่ใน sum()",
        ),
        example: "SELECT name, stock,\r\n  CASE WHEN stock = 0 THEN 'out of stock'\r\n       WHEN stock < 20 THEN 'low'\r\n       ELSE 'ok' END AS level\r\nFROM product;",
        exercise: w("Show each order_id with 'big' when its total (sum of qty * price) is 300 or more, else 'small'.", "แสดง order_id แต่ละใบ พร้อมคำว่า 'big' ถ้ายอดรวม (ผลรวม qty * price) ตั้งแต่ 300 ขึ้นไป ไม่อย่างนั้น 'small'"),
        answer: "SELECT order_id, CASE WHEN sum(qty * price) >= 300 THEN 'big' ELSE 'small' END FROM order_item GROUP BY order_id;",
        check: Check::Rows { ordered: false },
    },
    Lesson {
        title: w("13. INSERT: adding rows", "13. INSERT: เพิ่มแถว"),
        text: w(
            "INSERT INTO adds rows. Name the columns, then give the values in the same order; a column left out gets its default (an INTEGER PRIMARY KEY numbers itself):\r\n\r\n    INSERT INTO category (name) VALUES ('Fruit');\r\n\r\nSeveral rows at once: VALUES ('a'), ('b'). Run changes the practice data; Reset Practice Data puts it back. Check My Answer always works on a fresh copy.",
            "INSERT INTO ใช้เพิ่มแถว ระบุชื่อคอลัมน์ แล้วใส่ค่าตามลำดับเดียวกัน คอลัมน์ที่ไม่ใส่จะได้ค่าเริ่มต้น (INTEGER PRIMARY KEY จะเรียงเลขให้เอง):\r\n\r\n    INSERT INTO category (name) VALUES ('Fruit');\r\n\r\nเพิ่มหลายแถวพร้อมกัน: VALUES ('a'), ('b') การกด รัน จะแก้ข้อมูลฝึกหัดจริง กด 'ทำข้อมูลฝึกหัดใหม่' เพื่อคืนค่าเดิม ส่วน 'ตรวจคำตอบ' ทำงานกับสำเนาใหม่เสมอ",
        ),
        example: "INSERT INTO category (name) VALUES ('Fruit');\r\nSELECT * FROM category;",
        exercise: w("Add the product 'Mango Smoothie' in category 1, price 65, stock 25.", "เพิ่มสินค้า 'Mango Smoothie' หมวด 1 ราคา 65 สต็อก 25"),
        answer: "INSERT INTO product (name, category_id, price, stock) VALUES ('Mango Smoothie', 1, 65, 25);",
        check: Check::After("SELECT name, category_id, price, stock FROM product ORDER BY id"),
    },
    Lesson {
        title: w("14. UPDATE and DELETE", "14. UPDATE และ DELETE"),
        text: w(
            "UPDATE changes values, DELETE removes rows. Both work on every row WHERE chooses - and on every row of the table when there is no WHERE, so write the WHERE first and try it as a SELECT:\r\n\r\n    SELECT * FROM product WHERE id = 3;          -- look first\r\n    UPDATE product SET stock = stock + 50 WHERE id = 3;\r\n    DELETE FROM order_item WHERE order_id = 14;",
            "UPDATE ใช้แก้ค่า DELETE ใช้ลบแถว ทั้งสองทำกับทุกแถวที่ WHERE เลือก และถ้าไม่มี WHERE จะทำกับทุกแถวในตาราง จึงควรเขียน WHERE ก่อนแล้วลองเป็น SELECT ดูก่อน:\r\n\r\n    SELECT * FROM product WHERE id = 3;          -- ดูก่อน\r\n    UPDATE product SET stock = stock + 50 WHERE id = 3;\r\n    DELETE FROM order_item WHERE order_id = 14;",
        ),
        example: "UPDATE product SET stock = stock + 50 WHERE id = 3;\r\nSELECT name, stock FROM product WHERE id = 3;",
        exercise: w("Raise the price of every product in category 2 (Bakery) by 10 percent.", "ขึ้นราคาสินค้าทุกชิ้นในหมวด 2 (Bakery) อีก 10 เปอร์เซ็นต์"),
        answer: "UPDATE product SET price = price * 1.1 WHERE category_id = 2;",
        check: Check::After("SELECT id, round(price, 2) FROM product ORDER BY id"),
    },
    Lesson {
        title: w("15. CREATE TABLE and rules", "15. CREATE TABLE และกฎของข้อมูล"),
        text: w(
            "CREATE TABLE makes a table: each column a name and a type, and rules the database keeps for you:\r\n\r\n    PRIMARY KEY     each row's own id\r\n    NOT NULL        a value must be given\r\n    UNIQUE          no two rows the same\r\n    DEFAULT 0       the value when none is given\r\n    CHECK (...)     a condition every row must meet\r\n    REFERENCES t(id)  a value from another table\r\n\r\nThe example adds a supplier twice: the second time UNIQUE refuses it.",
            "CREATE TABLE ใช้สร้างตาราง แต่ละคอลัมน์มีชื่อและชนิด และใส่กฎที่ฐานข้อมูลดูแลให้ได้:\r\n\r\n    PRIMARY KEY     รหัสประจำแถว\r\n    NOT NULL        ต้องมีค่าเสมอ\r\n    UNIQUE          ห้ามซ้ำกัน\r\n    DEFAULT 0       ค่าที่ใช้เมื่อไม่ได้ใส่\r\n    CHECK (...)     เงื่อนไขที่ทุกแถวต้องผ่าน\r\n    REFERENCES t(id)  ค่าที่ต้องมีอยู่ในอีกตาราง\r\n\r\nตัวอย่างเพิ่มผู้ขายชื่อเดิมสองครั้ง ครั้งที่สอง UNIQUE จะไม่ยอม",
        ),
        example: "CREATE TABLE supplier (\r\n  id    INTEGER PRIMARY KEY,\r\n  name  TEXT NOT NULL UNIQUE,\r\n  phone TEXT\r\n);\r\nINSERT INTO supplier (name) VALUES ('Siam Foods');\r\nINSERT INTO supplier (name) VALUES ('Siam Foods');",
        exercise: w(
            "Make the table review: id INTEGER PRIMARY KEY, product_id INTEGER NOT NULL REFERENCES product(id), stars INTEGER CHECK (stars BETWEEN 1 AND 5), note TEXT.",
            "สร้างตาราง review: id INTEGER PRIMARY KEY, product_id INTEGER NOT NULL REFERENCES product(id), stars INTEGER CHECK (stars BETWEEN 1 AND 5), note TEXT",
        ),
        answer: "CREATE TABLE review (id INTEGER PRIMARY KEY, product_id INTEGER NOT NULL REFERENCES product(id), stars INTEGER CHECK (stars BETWEEN 1 AND 5), note TEXT);",
        check: Check::After("PRAGMA table_info(review)"),
    },
    Lesson {
        title: w("16. Indexes and the plan", "16. Index และแผนการรัน"),
        text: w(
            "Without an index, finding rows means reading the whole table (SCAN). An index is a sorted list of one column's values that leads straight to the rows (SEARCH), like a book's index.\r\n\r\nPress Plan on the example: it says SCAN order_item. Then run CREATE INDEX order_item_product ON order_item (product_id); and press Plan again: SEARCH ... USING INDEX. An index makes finding faster and adding a little slower.",
            "ถ้าไม่มี index การหาแถวต้องอ่านทั้งตาราง (SCAN) index คือรายการค่าของคอลัมน์ที่เรียงไว้แล้ว ชี้ตรงไปที่แถวได้เลย (SEARCH) เหมือนดัชนีท้ายหนังสือ\r\n\r\nกด แผนการรัน ที่ตัวอย่าง: จะเห็น SCAN order_item จากนั้นรัน CREATE INDEX order_item_product ON order_item (product_id); แล้วกด แผนการรัน อีกครั้ง: จะเป็น SEARCH ... USING INDEX index ทำให้ค้นเร็วขึ้น แต่การเพิ่มข้อมูลช้าลงเล็กน้อย",
        ),
        example: "SELECT * FROM order_item WHERE product_id = 1;",
        exercise: w("Make an index named customer_city on the city column of customer.", "สร้าง index ชื่อ customer_city บนคอลัมน์ city ของตาราง customer"),
        answer: "CREATE INDEX customer_city ON customer (city);",
        check: Check::After("SELECT name, tbl_name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL ORDER BY name"),
    },
    Lesson {
        title: w("17. Transactions", "17. Transaction (ทำทั้งหมดหรือไม่ทำเลย)"),
        text: w(
            "A transaction makes several changes count as one: all of them, or none. BEGIN starts it, COMMIT keeps it, ROLLBACK throws it away:\r\n\r\n    BEGIN;\r\n    DELETE FROM order_item;\r\n    SELECT count(*) FROM order_item;   -- 0\r\n    ROLLBACK;\r\n    SELECT count(*) FROM order_item;   -- all back\r\n\r\nA bank moving money takes it from one account and gives it to the other in one transaction.",
            "Transaction ทำให้การแก้หลายอย่างนับเป็นงานเดียว: สำเร็จทั้งหมดหรือไม่เกิดเลย BEGIN เริ่ม COMMIT เก็บผล ROLLBACK ยกเลิก:\r\n\r\n    BEGIN;\r\n    DELETE FROM order_item;\r\n    SELECT count(*) FROM order_item;   -- 0\r\n    ROLLBACK;\r\n    SELECT count(*) FROM order_item;   -- กลับมาครบ\r\n\r\nเหมือนธนาคารโอนเงิน: หักบัญชีหนึ่งและเพิ่มอีกบัญชีในงานเดียวกัน",
        ),
        example: "BEGIN;\r\nDELETE FROM order_item;\r\nSELECT count(*) FROM order_item;\r\nROLLBACK;\r\nSELECT count(*) FROM order_item;",
        exercise: w(
            "In one transaction: set order 14's status to 'paid', and add 1 Pen (product 11, price 15) to order 14.",
            "ใน transaction เดียว: เปลี่ยนสถานะ (status) ของใบสั่งซื้อ 14 เป็น 'paid' และเพิ่มปากกา (product 11 ราคา 15) จำนวน 1 ชิ้นเข้าไปในใบสั่งซื้อ 14",
        ),
        answer: "BEGIN;\r\nUPDATE orders SET status = 'paid' WHERE id = 14;\r\nINSERT INTO order_item (order_id, product_id, qty, price) VALUES (14, 11, 1, 15);\r\nCOMMIT;",
        check: Check::After("SELECT o.status, i.product_id, i.qty, i.price FROM orders o JOIN order_item i ON i.order_id = o.id WHERE o.id = 14 ORDER BY i.product_id"),
    },
    Lesson {
        title: w("18. Views and WITH", "18. View และ WITH"),
        text: w(
            "A view is a saved query you use like a table:\r\n\r\n    CREATE VIEW order_total AS\r\n      SELECT order_id, sum(qty * price) AS total FROM order_item GROUP BY order_id;\r\n    SELECT * FROM order_total WHERE total > 300;\r\n\r\nWITH names a query for one statement only, so a long query reads in steps:\r\n\r\n    WITH big AS (SELECT * FROM order_total WHERE total > 300)\r\n    SELECT count(*) FROM big;",
            "View คือคิวรีที่บันทึกไว้ แล้วใช้เหมือนเป็นตาราง:\r\n\r\n    CREATE VIEW order_total AS\r\n      SELECT order_id, sum(qty * price) AS total FROM order_item GROUP BY order_id;\r\n    SELECT * FROM order_total WHERE total > 300;\r\n\r\nWITH ตั้งชื่อให้คิวรีใช้เฉพาะในคำสั่งนั้น ทำให้คิวรียาว ๆ อ่านง่ายเป็นขั้นตอน:\r\n\r\n    WITH big AS (SELECT * FROM order_total WHERE total > 300)\r\n    SELECT count(*) FROM big;",
        ),
        example: "WITH total AS (\r\n  SELECT order_id, sum(qty * price) AS amount FROM order_item GROUP BY order_id\r\n)\r\nSELECT o.id, o.status, t.amount\r\nFROM orders o JOIN total t ON t.order_id = o.id\r\nORDER BY t.amount DESC;",
        exercise: w(
            "Show each customer's name and how much they spent: the sum of qty * price over their orders that are not 'cancelled'. Only customers who spent something.",
            "แสดงชื่อลูกค้าแต่ละคนและยอดที่ใช้จ่าย: ผลรวม qty * price ของใบสั่งซื้อที่ไม่ใช่ 'cancelled' เฉพาะลูกค้าที่มียอดซื้อ",
        ),
        answer: "WITH spent AS (\r\n  SELECT o.customer_id, sum(i.qty * i.price) AS total\r\n  FROM orders o JOIN order_item i ON i.order_id = o.id\r\n  WHERE o.status <> 'cancelled'\r\n  GROUP BY o.customer_id\r\n)\r\nSELECT c.name, s.total FROM customer c JOIN spent s ON s.customer_id = c.id;",
        check: Check::Rows { ordered: false },
    },
];

/// Where the practice data is kept: `lessons\practice.phdb` beside the settings.
pub fn practice_path() -> PathBuf {
    crate::saved::folder().join("lessons").join("practice.phdb")
}

/// A connection to the practice file at `path`.
pub fn conn(path: &Path) -> Connection {
    Connection { kind: Kind::Sqlite, host: path.to_string_lossy().to_string(), ..Default::default() }
}

/// The practice data made again at `path`, as it starts: the file and what is beside it gone first.
pub fn make(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
    let b = conn(path).query_sets(None, PRACTICE_SQL);
    match b.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// The practice data, made when it is not there yet.
pub fn ensure() -> Result<PathBuf, String> {
    let p = practice_path();
    if !p.is_file() {
        make(&p)?;
    }
    Ok(p)
}

/// What came of a check.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Correct,
    /// Not yet, and why, in the learner's language.
    NotYet(String),
}

/// The rows a script ended with: its last result that has columns.
fn last_rows(b: &phai_data::Batch) -> Option<&Grid> {
    b.sets.iter().rev().find(|g| !g.columns.is_empty())
}

/// A fresh copy of the practice data, in the temporary folder; gone when dropped.
struct Fresh(PathBuf);

impl Fresh {
    fn new(which: &str) -> Result<Fresh, String> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("phai-dbstudio-lesson-{}-{n}-{which}.phdb", std::process::id()));
        make(&p)?;
        Ok(Fresh(p))
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        crate::engine::forget(&self.0.to_string_lossy());
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut p = self.0.as_os_str().to_owned();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }
}

/// `mine` checked against lesson `l`'s answer, each run on a fresh copy of the practice data.
pub fn check(l: &Lesson, mine: &str) -> Result<Verdict, String> {
    use phai_ui::text::{t, tf};
    if mine.trim().is_empty() {
        return Ok(Verdict::NotYet(t("Write your SQL in the box first").to_string()));
    }
    let (a, b) = (Fresh::new("mine")?, Fresh::new("answer")?);
    let (ca, cb) = (conn(&a.0), conn(&b.0));
    let ran = ca.query_sets(None, mine);
    if let Some(e) = &ran.error {
        return Ok(Verdict::NotYet(tf("Your SQL stopped with an error: {0}", &[e])));
    }
    let answered = cb.query_sets(None, l.answer);
    if let Some(e) = &answered.error {
        return Err(format!("the lesson's own answer failed: {e}"));
    }
    let (got, want, ordered) = match l.check {
        Check::Rows { ordered } => {
            let Some(got) = last_rows(&ran).cloned() else { return Ok(Verdict::NotYet(t("Your SQL gives no rows to compare: write a SELECT").to_string())) };
            (got, last_rows(&answered).cloned().unwrap_or_default(), ordered)
        }
        Check::After(q) => (ca.query(None, q)?, cb.query(None, q)?, true),
    };
    Ok(compare(&got, &want, ordered, matches!(l.check, Check::After(_))))
}

/// What the learner got against what the answer gives.
fn compare(got: &Grid, want: &Grid, ordered: bool, after: bool) -> Verdict {
    use phai_ui::text::{t, tf};
    if got.columns.len() != want.columns.len() {
        return Verdict::NotYet(tf("Your rows have {0} column(s); the answer has {1}", &[&got.columns.len(), &want.columns.len()]));
    }
    if got.rows.len() != want.rows.len() {
        let what = if after { "After your SQL the data has {0} row(s) where the answer leaves {1}" } else { "Your SQL gives {0} row(s); the answer gives {1}" };
        return Verdict::NotYet(tf(what, &[&got.rows.len(), &want.rows.len()]));
    }
    let (mut g, mut w) = (got.rows.clone(), want.rows.clone());
    if !ordered {
        g.sort();
        w.sort();
    }
    if g == w {
        return Verdict::Correct;
    }
    if ordered && !after {
        let (mut a, mut b) = (g.clone(), w.clone());
        a.sort();
        b.sort();
        if a == b {
            return Verdict::NotYet(t("The rows are right but not in the order asked for").to_string());
        }
    }
    let i = g.iter().zip(&w).position(|(a, b)| a != b).unwrap_or(0);
    Verdict::NotYet(tf("A row differs: yours is {0}, the answer has {1}", &[&g[i].join(" | "), &w[i].join(" | ")]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every lesson's example runs on the practice data (lesson 15's on purpose stops at its
    /// second INSERT, which UNIQUE refuses), and every answer passes its own check, on phai-sql.
    #[test]
    fn every_example_runs_and_every_answer_passes() {
        crate::engine::install();
        let p = std::env::temp_dir().join(format!("phai-dbstudio-lessons-{}.phdb", std::process::id()));
        for (i, l) in LESSONS.iter().enumerate() {
            make(&p).unwrap();
            let b = conn(&p).query_sets(None, l.example);
            if i == 14 {
                assert!(b.error.as_deref().is_some_and(|e| e.contains("UNIQUE")), "lesson 15: {b:?}");
            } else {
                assert_eq!(b.error, None, "lesson {}'s example", i + 1);
                assert!(last_rows(&b).is_some_and(|g| !g.rows.is_empty()), "lesson {}'s example gives rows", i + 1);
            }
            assert_eq!(check(l, l.answer), Ok(Verdict::Correct), "lesson {}'s answer", i + 1);
            assert!(!l.title.th.is_empty() && !l.text.th.is_empty() && !l.exercise.th.is_empty());
        }
        crate::engine::forget(&p.to_string_lossy());
        let _ = std::fs::remove_file(&p);
    }

    /// What a learner gets wrong is said: too many rows, a wrong column count, the wrong order,
    /// an error, a change that leaves different data; another right way passes.
    #[test]
    fn wrong_answers_are_told_why_and_other_right_ones_pass() {
        crate::engine::install();
        let not_yet = |l: usize, sql: &str| match check(&LESSONS[l], sql).unwrap() {
            Verdict::NotYet(why) => why,
            Verdict::Correct => panic!("{sql} passed lesson {}", l + 1),
        };
        assert!(not_yet(1, "SELECT name, phone FROM customer").contains("row(s)"));
        assert!(not_yet(1, "SELECT name FROM customer WHERE city = 'Bangkok'").contains("column(s)"));
        assert!(not_yet(4, "SELECT name, joined FROM customer ORDER BY joined LIMIT 5").contains("row") );
        assert!(not_yet(1, "SELEC name FROM customer").contains("error"));
        assert!(not_yet(13, "UPDATE product SET price = price * 1.2 WHERE category_id = 2").contains("differs"));
        assert!(not_yet(0, "").contains("first"));
        // Another way to the same rows.
        assert_eq!(check(&LESSONS[9], "SELECT name FROM customer WHERE id NOT IN (SELECT customer_id FROM orders)"), Ok(Verdict::Correct));
        assert_eq!(check(&LESSONS[13], "UPDATE product SET price = price + price / 10 WHERE category_id = 2"), Ok(Verdict::Correct));
        assert_eq!(check(&LESSONS[4], "SELECT name, joined FROM customer ORDER BY id DESC LIMIT 5"), Ok(Verdict::Correct), "the same rows in the same order");
    }

    /// The order matters only where the lesson asks for it, and is then named as the fault.
    #[test]
    fn the_order_is_named_when_it_is_the_fault() {
        let g = |rows: &[&str]| Grid { columns: vec!["x".into()], rows: rows.iter().map(|r| vec![r.to_string()]).collect(), affected: 0, cut: false };
        assert_eq!(compare(&g(&["b", "a"]), &g(&["a", "b"]), false, false), Verdict::Correct);
        assert!(matches!(compare(&g(&["b", "a"]), &g(&["a", "b"]), true, false), Verdict::NotYet(w) if w.contains("order")));
    }
}
