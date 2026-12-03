# The whole guide on one page

:: Every statement of the guide, short and grouped, each with a one-line example and a link to the chapter that teaches it.

## The order of a SELECT

Open this page when you can't remember how a statement is written. The examples in the tables use the practice shop's data, so you can type nearly all of them. For the full story, follow the chapter number in the last column.

One query can use many parts at once, but they must **always be written in this order**. This one finds the sales of each category, from orders that weren't cancelled, keeps the categories that sold more than 500 baht, and puts the biggest first:

```sql
SELECT c.name AS category, sum(oi.qty * oi.price) AS sales
FROM order_item AS oi
JOIN orders AS o ON o.id = oi.order_id
JOIN product AS p ON p.id = oi.product_id
JOIN category AS c ON c.id = p.category_id
WHERE o.status <> 'cancelled'
GROUP BY c.name
HAVING sum(oi.qty * oi.price) > 500
ORDER BY sales DESC
LIMIT 3;
```

Three categories, `Stationery` the best at 1,065 baht. `Drinks` (610 baht) passes the `HAVING` too, but `LIMIT 3` leaves it out.

The database doesn't work in the order the parts are written, but in the order of this table. Knowing it explains why `WHERE` can't filter by `sum()` (there are no groups yet: that is `HAVING`'s job) and why `ORDER BY` can use a name (alias) given in the `SELECT`:

| Step | Part | What it does |
|---|---|---|
| 1 | `FROM` / `JOIN` | gathers the rows from the tables |
| 2 | `WHERE` | filters row by row |
| 3 | `GROUP BY` | makes the groups |
| 4 | `HAVING` | filters group by group |
| 5 | `SELECT` | works out the columns shown (aliases are born here) |
| 6 | `ORDER BY` | sorts |
| 7 | `LIMIT` / `OFFSET` | keeps only some of the rows |

## Reading, filtering and sorting

### Reading

| To | Example | Chapter |
|---|---|---|
| choose columns | `SELECT name, price FROM product;` | [2](02-select.html) |
| every column | `SELECT * FROM category;` | [2](02-select.html) |
| drop repeated rows | `SELECT DISTINCT city FROM customer;` | [2](02-select.html) |
| work out and name a column | `SELECT name, price * 1.07 AS with_vat FROM product;` | [7](07-expressions.html) |
| round | `SELECT round(10 / 3.0, 2);` | [7](07-expressions.html) |
| change a type | `SELECT CAST('42' AS INTEGER) + 1;` | [7](07-expressions.html) |

### Filtering

| To | Example | Chapter |
|---|---|---|
| compare | `SELECT name FROM product WHERE price > 50;` | [3](03-where.html) |
| and / or | `SELECT name FROM product WHERE price < 50 AND stock > 0;` | [4](04-and-or-in.html) |
| one of a list | `SELECT name FROM customer WHERE city IN ('Bangkok', 'Phuket');` | [4](04-and-or-in.html) |
| in a range | `SELECT name FROM product WHERE price BETWEEN 30 AND 60;` | [4](04-and-or-in.html) |
| starts with | `SELECT name FROM product WHERE name LIKE 'C%';` | [5](05-like-null.html) |
| no value | `SELECT name FROM customer WHERE phone IS NULL;` | [5](05-like-null.html) |
| a stand-in for NULL | `SELECT name, coalesce(phone, '-') FROM customer;` | [5](05-like-null.html) |

### Sorting and cutting

| To | Example | Chapter |
|---|---|---|
| sort, smallest first | `SELECT name, price FROM product ORDER BY price;` | [6](06-order-limit.html) |
| sort, biggest first | `SELECT name, price FROM product ORDER BY price DESC;` | [6](06-order-limit.html) |
| sort by several columns | `SELECT name, city FROM customer ORDER BY city, name;` | [6](06-order-limit.html) |
| only N rows | `SELECT name, price FROM product ORDER BY price DESC LIMIT 3;` | [6](06-order-limit.html) |
| the next page | `SELECT name FROM product ORDER BY id LIMIT 5 OFFSET 5;` | [6](06-order-limit.html) |

### Dates and times

| To | Example | Chapter |
|---|---|---|
| today | `SELECT date('now');` | [8](08-dates.html) |
| add days | `SELECT date('2026-12-01', '+7 days');` | [8](08-dates.html) |
| year and month | `SELECT strftime('%Y-%m', ordered) FROM orders;` | [8](08-dates.html) |
| days between | `SELECT julianday('2026-12-01') - julianday(joined) FROM customer;` | [8](08-dates.html) |
| end of the month | `SELECT date('2026-02-10', 'start of month', '+1 month', '-1 day');` | [8](08-dates.html) |

## Summing up and joining

### Summing up and grouping

| To | Example | Chapter |
|---|---|---|
| count, sum, average | `SELECT count(*), sum(stock), avg(price) FROM product;` | [9](09-aggregates.html) |
| smallest, biggest | `SELECT min(price), max(price) FROM product;` | [9](09-aggregates.html) |
| count distinct values | `SELECT count(DISTINCT city) FROM customer;` | [9](09-aggregates.html) |
| sum up per group | `SELECT city, count(*) FROM customer GROUP BY city;` | [10](10-group-by.html) |
| filter groups | `SELECT city, count(*) FROM customer GROUP BY city HAVING count(*) >= 3;` | [10](10-group-by.html) |
| join a group's values | `SELECT city, group_concat(name, ', ') FROM customer GROUP BY city;` | [10](10-group-by.html) |

### JOIN

| To | Example | Chapter |
|---|---|---|
| matching rows | `SELECT p.name, c.name FROM product AS p JOIN category AS c ON c.id = p.category_id;` | [11](11-join.html) |
| keep every left row | `SELECT c.name, o.id FROM customer AS c LEFT JOIN orders AS o ON o.customer_id = c.id;` | [12](12-outer-join.html) |
| left rows with no match | `SELECT c.name FROM customer AS c LEFT JOIN orders AS o ON o.customer_id = c.id WHERE o.id IS NULL;` | [12](12-outer-join.html) |

### Subqueries, sets and CASE

| To | Example | Chapter |
|---|---|---|
| compare with a subquery's value | `SELECT name FROM product WHERE price > (SELECT avg(price) FROM product);` | [13](13-subqueries.html) |
| in a subquery's result | `SELECT name FROM customer WHERE id IN (SELECT customer_id FROM orders);` | [13](13-subqueries.html) |
| is there a matching row? | `SELECT name FROM customer AS c WHERE NOT EXISTS (SELECT 1 FROM orders AS o WHERE o.customer_id = c.id);` | [13](13-subqueries.html) |
| two results together | `SELECT name FROM category UNION ALL SELECT name FROM product;` | [14](14-union.html) |
| in the first, not the second | `SELECT id FROM customer EXCEPT SELECT customer_id FROM orders;` | [14](14-union.html) |
| in both | `SELECT customer_id FROM orders WHERE status = 'paid' INTERSECT SELECT customer_id FROM orders WHERE status = 'shipped';` | [14](14-union.html) |
| a value by condition | `SELECT name, CASE WHEN stock = 0 THEN 'sold out' ELSE 'in stock' END FROM product;` | [15](15-case.html) |

## Changing data

### Adding, changing, deleting

| To | Example | Chapter |
|---|---|---|
| add a row | `INSERT INTO category (name) VALUES ('Toys');` | [16](16-insert.html) |
| add several rows | `INSERT INTO category (name) VALUES ('Fruit'), ('Pet');` | [16](16-insert.html) |
| add from a query | `INSERT INTO category (name) SELECT upper(name) FROM category WHERE id = 1;` | [16](16-insert.html) |
| change values | `UPDATE product SET price = price + 5 WHERE id = 11;` | [17](17-update-delete.html) |
| delete rows | `DELETE FROM category WHERE name = 'Pet';` | [17](17-update-delete.html) |
| add, or change if there | `INSERT INTO category (id, name) VALUES (5, 'Toys & Games') ON CONFLICT (id) DO UPDATE SET name = excluded.name;` | [18](18-upsert-returning.html) |
| see the rows just changed | `UPDATE product SET stock = stock + 10 WHERE stock = 0 RETURNING id, name, stock;` | [18](18-upsert-returning.html) |

### Transactions

| To | Example | Chapter |
|---|---|---|
| start | `BEGIN;` | [19](19-transactions.html) |
| keep it all | `COMMIT;` | [19](19-transactions.html) |
| undo it all | `ROLLBACK;` | [19](19-transactions.html) |
| a point to return to | `SAVEPOINT before_price;` | [19](19-transactions.html) |
| back to that point | `ROLLBACK TO before_price;` | [19](19-transactions.html) |

## Designing a database

### Tables and their rules

```sql norun
CREATE TABLE supplier (
  id      INTEGER PRIMARY KEY,                 -- the row's number
  name    TEXT NOT NULL UNIQUE,                -- never empty, never twice
  phone   TEXT,
  rating  INTEGER DEFAULT 3 CHECK (rating BETWEEN 1 AND 5),
  category_id INTEGER REFERENCES category(id)  -- foreign key
);
```

| To | Example | Chapter |
|---|---|---|
| make a table | `CREATE TABLE supplier (id INTEGER PRIMARY KEY, name TEXT NOT NULL);` | [20](20-create-table.html) |
| a table with strict types | `CREATE TABLE note (id INTEGER PRIMARY KEY, body TEXT) STRICT;` | [20](20-create-table.html) |
| a column's rules | `NOT NULL`, `UNIQUE`, `DEFAULT 0`, `CHECK (price >= 0)` | [21](21-constraints.html) |
| point to another table | `category_id INTEGER REFERENCES category(id)` | [22](22-foreign-keys.html) |
| turn foreign keys on | `PRAGMA foreign_keys = ON;` | [22](22-foreign-keys.html) |
| add a column | `ALTER TABLE supplier ADD COLUMN phone TEXT;` | [23](23-alter.html) |
| rename a column | `ALTER TABLE supplier RENAME COLUMN phone TO tel;` | [23](23-alter.html) |
| drop a column | `ALTER TABLE supplier DROP COLUMN tel;` | [23](23-alter.html) |
| rename a table | `ALTER TABLE supplier RENAME TO vendor;` | [23](23-alter.html) |
| drop a table | `DROP TABLE vendor;` | [20](20-create-table.html) |
| see a table's columns | `PRAGMA table_info(product);` | [20](20-create-table.html) |

### Indexes and views

| To | Example | Chapter |
|---|---|---|
| make an index | `CREATE INDEX customer_city ON customer(city);` | [25](25-indexes.html) |
| a unique index | `CREATE UNIQUE INDEX customer_phone ON customer(phone);` | [25](25-indexes.html) |
| see a table's indexes | `PRAGMA index_list(customer);` | [25](25-indexes.html) |
| drop an index | `DROP INDEX customer_phone;` | [25](25-indexes.html) |
| make a view | `CREATE VIEW in_stock AS SELECT id, name, stock FROM product WHERE stock > 0;` | [30](30-views.html) |
| use a view | `SELECT * FROM in_stock;` | [30](30-views.html) |
| drop a view | `DROP VIEW in_stock;` | [30](30-views.html) |

### Triggers

A trigger is a statement the database runs by itself when data changes, for example taking stock whenever a new order item comes in ([chapter 31](31-triggers.html)):

```sql norun
CREATE TRIGGER take_stock AFTER INSERT ON order_item
BEGIN
  UPDATE product SET stock = stock - NEW.qty WHERE id = NEW.product_id;
END;

DROP TRIGGER take_stock;
```

## Advanced

### WITH and window functions

| To | Example | Chapter |
|---|---|---|
| name a part of a query | `WITH cheap AS (SELECT * FROM product WHERE price < 40) SELECT name FROM cheap;` | [26](26-with.html) |
| a recursive query | `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5) SELECT i FROM n;` | [27](27-recursive.html) |
| number the rows | `SELECT name, price, row_number() OVER (ORDER BY price DESC, id) AS n FROM product ORDER BY n;` | [28](28-window.html) |
| rank within each group | `SELECT category_id, name, rank() OVER (PARTITION BY category_id ORDER BY price DESC) AS r FROM product ORDER BY category_id, r;` | [28](28-window.html) |
| the previous row's value | `SELECT id, ordered, lag(ordered) OVER (ORDER BY id) FROM orders;` | [28](28-window.html) |
| a running total | `SELECT name, stock, sum(stock) OVER (ORDER BY id ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) FROM product;` | [29](29-window-frames.html) |

### JSON

| To | Example | Chapter |
|---|---|---|
| make JSON | `SELECT json_object('name', name, 'price', price) FROM product;` | [32](32-json.html) |
| read a value in JSON | `SELECT json_extract('{"a": {"b": 5}}', '$.a.b');` | [32](32-json.html) |
| read it, the short way | `SELECT '{"name": "Coffee"}' ->> '$.name';` | [32](32-json.html) |
| an array as rows | `SELECT value FROM json_each('[10, 20, 30]');` | [32](32-json.html) |
| rows into an array | `SELECT json_group_array(name) FROM category;` | [32](32-json.html) |

### Text

| To | Example | Chapter |
|---|---|---|
| upper and lower case | `SELECT upper(name), lower(name) FROM category;` | [33](33-text-thai.html) |
| length | `SELECT name, length(name) FROM product;` | [33](33-text-thai.html) |
| take a part | `SELECT substr(phone, 1, 3) FROM customer;` | [33](33-text-thai.html) |
| replace | `SELECT replace(phone, '-', '') FROM customer;` | [33](33-text-thai.html) |
| trim spaces | `SELECT trim('  Coffee  ');` | [33](33-text-thai.html) |
| find where | `SELECT name, instr(name, ' ') FROM customer;` | [33](33-text-thai.html) |
| format | `SELECT format('%s costs %.2f baht', name, price) FROM product;` | [33](33-text-thai.html) |

Text is joined with `||`:

```sql
SELECT name || ' (' || city || ')' AS who FROM customer WHERE city = 'Phuket';
```

Thai dictionary order is `COLLATE THAI`, Phai SQL's own (SQLite hasn't got it). See how ไก่ (chicken) comes before ขนม (sweets): Thai words are ordered by their consonants, and ก comes before ข, whatever vowel is written first:

```sql phai
SELECT column1 AS word FROM (VALUES ('ขนม'), ('ไก่'), ('กาแฟ')) ORDER BY word COLLATE THAI;
```

## In real work

| To | Example | Chapter |
|---|---|---|
| is there any? (stops at the first) | `SELECT EXISTS (SELECT 1 FROM orders WHERE customer_id = 1);` | [34](34-performance.html) |
| a range, not a function | `SELECT id FROM orders WHERE ordered >= '2026-10-01' AND ordered < '2026-11-01';` | [34](34-performance.html) |
| pack the file | `VACUUM;` | [34](34-performance.html) |
| a parameter | `SELECT name FROM product WHERE id = ?;` | [35](35-safety.html) |
| back up to a new file | `VACUUM INTO 'backup.db';` | [35](35-safety.html) |
| check the file | `PRAGMA integrity_check;` | [35](35-safety.html) |

> [!TIP]
> Phai SQL has no `EXPLAIN QUERY PLAN` yet. Phai Database Studio shows a query's plan: the *Plan* button on the SQL tab (or <kbd>Ctrl</kbd>+<kbd>L</kbd>) ([chapter 34](34-performance.html)).

> [!TRY]
> Put several things together in one query:
> 1. Show each customer's name and how many orders they have, including those who have never ordered (as 0), most first, then by name.
> 2. Show the 3 products sold in the largest numbers (the sum of `qty`), from orders that weren't cancelled.
> 3. With `WITH`, find the sales of each month (`strftime('%Y-%m', ordered)`), leaving out cancelled orders, then add a running total with a window function.

```sql answer
SELECT c.name, count(o.id) AS orders
FROM customer AS c
LEFT JOIN orders AS o ON o.customer_id = c.id
GROUP BY c.id
ORDER BY orders DESC, c.name;

SELECT p.name, sum(oi.qty) AS sold
FROM order_item AS oi
JOIN orders AS o ON o.id = oi.order_id
JOIN product AS p ON p.id = oi.product_id
WHERE o.status <> 'cancelled'
GROUP BY p.id
ORDER BY sold DESC, p.name
LIMIT 3;

WITH monthly AS (
  SELECT strftime('%Y-%m', o.ordered) AS month, sum(oi.qty * oi.price) AS sales
  FROM orders AS o
  JOIN order_item AS oi ON oi.order_id = o.id
  WHERE o.status <> 'cancelled'
  GROUP BY month
)
SELECT month, sales, sum(sales) OVER (ORDER BY month) AS running_total
FROM monthly
ORDER BY month;
```
