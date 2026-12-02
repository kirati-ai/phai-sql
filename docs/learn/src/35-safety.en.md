# Using a database safely

:: How SQL injection happens and how parameters stop it, giving only the rights a job needs, backups, and the habits that keep data from being lost.

## SQL injection: when a user's text becomes a statement

Our shop has a product search box on its website. The user types a product name, and the program **joins that text into an SQL statement**, like this (in no language in particular):

```text
sql = "SELECT name, price FROM product WHERE name = '" + text + "'"
```

If the user types `Coffee`, the statement is:

```sql
SELECT name, price FROM product WHERE name = 'Coffee';
```

One row, Coffee: all good. But suppose someone with bad intentions types this into the search box:

```text
x' OR '1'='1
```

The `'` they typed closes our text too early, and the rest becomes **SQL**, no longer a product name:

```sql
SELECT name, price FROM product WHERE name = 'x' OR '1'='1';
```

`'1'='1'` is always true, so the query gives all 12 products. No harm done to the shop yet, but look at another text:

```text
x' UNION SELECT name, phone FROM customer --
```

```sql
SELECT name, price FROM product WHERE name = 'x' UNION SELECT name, phone FROM customer --';
```

The product search has become a way to read **the names and phone numbers of all 10 customers** (the phones show up in a column called `price`). The `--` turns our last `'` into a comment, so the statement is still valid SQL. This is **SQL injection**, a hole through which countless databases have leaked.

At a login page it is worse. If the program joins text the same way and someone types the name `admin' --`, the statement becomes this (the practice shop has no `users` table, so it is only shown):

```sql norun
SELECT id FROM users WHERE name = 'admin' --' AND password = 'anything';
```

The whole password check is now a comment: they are in as admin without knowing the password. And if the program runs several statements in one call (phai-sql's `execute` runs every statement separated by `;`), a text like `x'; DELETE FROM orders; --` deletes every order.

> [!WARN]
> "Filtering out the `'`" or replacing it yourself is not a good fix: forget it in one place and you leak, and there are other ways around it. The right way is **never to join a user's text into an SQL statement at all**. Use parameters, as the next section shows.

## Parameters: the statement and the values kept apart

Instead of joining text, you write the statement with **a place left for each value** and send the values separately. Those places are **parameters**, and they can be written several ways:

| Form | Example | The value comes from |
|---|---|---|
| `?` | `WHERE name = ?` | the values in order: the first, the second, ... |
| `?1`, `?2` | `WHERE id = ?2` | the second value (can be used again in the statement) |
| `:name` | `WHERE name = :name` | the value with that name (can be used again too) |

```sql norun
SELECT name, price FROM product WHERE name = ?;
UPDATE product SET stock = stock - ?1 WHERE id = ?2;
SELECT id, name FROM customer WHERE city = :city AND joined >= :since;
```

**Why it is safe:** the database reads and understands the statement before it sees any value. By then it knows the statement is only "find the products whose name equals a value", so whatever comes later can only be **a value**, never part of the statement, however many `'` or `--` it holds. The text `x' OR '1'='1` sent as a parameter is a search for a product named `x' OR '1'='1`, letter for letter, the same as this statement (in SQL, a `'` inside text is written `''`):

```sql
SELECT name, price FROM product WHERE name = 'x'' OR ''1''=''1';
```

There is no product of that name, so 0 rows: exactly right.

In a Rust program with phai-sql, the parameters' values are a list of `Value`s, in order (`?`, `?N` and `:name` all work; names are numbered in the order they first appear in the statement):

```text
use phai_sql::{Database, Value};

// Product search: text is whatever the user typed, and stays a value
let db = Database::open("shop.db")?;
let r = db.query(
    "SELECT name, price FROM product WHERE name = ?",
    &[Value::Text(text.to_string())],
)?;

// Find by id
let r = db.query("SELECT name, price FROM product WHERE id = ?", &[Value::Integer(5)])?;

// Take from stock: ?1 is how many, ?2 the product
let db = Database::open_writable("shop.db")?;
db.execute(
    "UPDATE product SET stock = stock - ?1 WHERE id = ?2",
    &[Value::Integer(2), Value::Integer(5)],
)?;
```

Every language has the same thing, sometimes under another name (prepared statements, bound parameters). The idea is always a fixed statement, with the values sent apart:

```text
Python:  cur.execute("SELECT name FROM product WHERE name = ?", (text,))
PHP PDO: $st = $pdo->prepare("SELECT name FROM product WHERE name = :name");
         $st->execute(['name' => $text]);
```

> [!TIP]
> A parameter can stand only for a **value**, not for a table's or a column's name. If users may choose the column to sort by, check their choice against a list of names the program knows (`name`, `price`) and use the name from that list, never their text. A "contains" search still works with a parameter: `WHERE name LIKE ?`, with the value `'%' + text + '%'`.

## Only the rights a job needs

However well a program is written, it may slip somewhere. **Least privilege** means each program and each person can do only what their work needs, so that a slip can do only that much harm.

- **A program that only reads opens the file read only.** In phai-sql, `Database::open` opens a file for reading: no statement that changes data can run. Keep `Database::open_writable` for programs that must write. A sales report page needs only the first.
- **The server's users.** When phai-sql runs as a server (for programs that speak to MySQL), each user has one of three roles: `owner` can do everything; `ai` (for AI agents) and `guest` **can only read**, and the columns the owner marks as private (in the table `_phai_columns`) come back masked and can't be used in `WHERE`, `ORDER BY` or a join, so their real values can't be guessed one try at a time. Give an AI or an outsider one of these roles, never `owner`.
- **Never keep passwords as plain text** in a table. Keep a hash made with a method meant for passwords: if the file leaks, the passwords still don't.

## Backups

Data can be lost in many ways: a disk fails, a file is deleted, or we run a wrong `DELETE` ourselves. One thing helps in every case: a **backup**, made regularly.

`VACUUM INTO` writes a copy of the whole database into a new file, packed and complete, while the database stays in use (this example writes a file, so it is shown, not run):

```sql norun
VACUUM INTO 'backup-2026-12-02.db';
```

The file must not exist yet (if it does, it is an error), which is why a date in its name is the custom.

- **Don't copy a database file while another program is writing to it**: the copy may be caught halfway. Use `VACUUM INTO`, or copy when nobody is using it.
- **Keep backups somewhere else.** A backup on the same disk goes when the disk goes.
- **Open a backup now and then.** A backup never tried may not work on the day it is needed.

Once a backup is open, have the database check the whole file with `PRAGMA integrity_check`. A good file answers with one word, `ok`; a damaged one says where it is damaged:

```sql
PRAGMA integrity_check;
```

## Habits before changing data

`UPDATE` and `DELETE` have no undo button, and forget the `WHERE` and they change **every row** of the table. These habits catch nearly every slip:

1. **Try it on a copy first.** For a big change, make a copy with `VACUUM INTO` and try the change there until you are sure.
2. **`SELECT` with the same `WHERE` first.** See that it gives exactly the rows you mean to change, no more and no fewer. Then turn the `SELECT ...` into `UPDATE ... SET ...`, keeping the `WHERE` letter for letter.
3. **`BEGIN` before a risky change.** Make the change and look at the result: if it is right, `COMMIT`; if not, `ROLLBACK` and everything is as it was ([chapter 19](19-transactions.html)).

For example, to raise the price of the stationery (category 4) by 5 baht each, first see which rows it will touch:

```sql
SELECT id, name, price FROM product WHERE category_id = 4;
```

3 rows, as meant. Now make the change inside a transaction and look before deciding:

```sql
BEGIN;
UPDATE product SET price = price + 5 WHERE category_id = 4;
SELECT id, name, price FROM product WHERE category_id = 4;
```

Say you change your mind (or see a mistake): `ROLLBACK`, and all 3 prices are back as they were:

```sql
ROLLBACK;
SELECT id, name, price FROM product WHERE category_id = 4;
```

> [!TIP]
> `RETURNING` ([chapter 18](18-upsert-returning.html)) helps too: `UPDATE ... RETURNING id, price` tells you at once which rows changed and to what.

## NULL traps

`NULL` means "unknown" ([chapter 5](05-like-null.html)), and it is behind most queries that "look right but give the wrong answer". The traps people fall into most:

```sql
SELECT count(*), count(phone) FROM customer;
```

`count(*)` counts every row (10), but `count(phone)` skips the rows whose `phone` is `NULL` (8).

```sql
SELECT count(*) FROM customer WHERE phone <> '081-234-5678';
```

7, not 9: for the 2 customers with no phone, `NULL <> '...'` isn't "true" but `NULL`, so their rows drop out. Were this a `DELETE`, it would quietly leave them behind.

```sql
SELECT NULL = NULL, NULL IS NULL, 'a' || NULL, coalesce(phone, '-') FROM customer WHERE id = 3;
```

- `= NULL` is never true: use `IS NULL` or `IS NOT NULL`.
- Anything joined to `NULL` is `NULL`: give it a stand-in with `coalesce()` first.
- `NOT IN` a list that holds a `NULL` gives no rows at all:

```sql
SELECT name FROM product WHERE id NOT IN (SELECT 1 UNION SELECT NULL);
```

0 rows, although 11 products aren't id 1. When the list comes from a subquery that might hold a `NULL`, use `NOT EXISTS` instead, or filter the `NULL`s out in the subquery.

> [!TRY]
> 1. A program joins text like this: `"SELECT id, name FROM customer WHERE city = '" + text + "'"`. If someone types `x' OR '1'='1`, what does the statement become? Run it and see how many rows it gives.
> 2. Write the statement of exercise 1 again with the parameter `:city` (just write it, don't run it), then run the statement that is the same as sending that text as a value.
> 3. You want to cut the price of the sold-out products (`stock = 0`) by 10%. `SELECT` first to see how many it touches, then change them in a transaction with `RETURNING` to see the new prices, and `ROLLBACK`.

```sql answer
SELECT id, name FROM customer WHERE city = 'x' OR '1'='1';

-- Exercise 2: SELECT id, name FROM customer WHERE city = :city
SELECT id, name FROM customer WHERE city = 'x'' OR ''1''=''1';

SELECT id, name, price FROM product WHERE stock = 0;
BEGIN;
UPDATE product SET price = price * 0.9 WHERE stock = 0 RETURNING id, name, price;
ROLLBACK;
```
