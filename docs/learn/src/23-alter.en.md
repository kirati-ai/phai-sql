# ALTER TABLE: changing a table that holds data

:: Add, rename and drop columns, rename tables, and the safe way to make every other change.

## Tables change as the shop grows

A table is rarely right forever. The shop starts sending receipts by email and needs an `email` column; a column name turns out to be unclear; a column is no longer used. `ALTER TABLE` changes a table **without losing the rows in it**. In SQLite (and phai-sql) it can do four things:

| Statement | What it does |
|---|---|
| `ALTER TABLE t ADD COLUMN ...` | adds a column at the end |
| `ALTER TABLE t RENAME TO new_name` | renames the table |
| `ALTER TABLE t RENAME COLUMN a TO b` | renames a column |
| `ALTER TABLE t DROP COLUMN c` | removes a column and its data |

Everything else (a column's type, `NOT NULL`, `CHECK`, a default) is changed with a recipe at the end of this chapter.

## ADD COLUMN

Add a column for the customer's email:

```sql
ALTER TABLE customer ADD COLUMN email TEXT;
SELECT id, name, email FROM customer LIMIT 3;
```

The new column goes at the end of the table, and every row already there gets its default value, here `NULL` because we gave none. Give a `DEFAULT` and the old rows get that instead. Mark every product as on sale (1) to begin with:

```sql
ALTER TABLE product ADD COLUMN on_sale INTEGER NOT NULL DEFAULT 1;
SELECT id, name, on_sale FROM product LIMIT 3;
```

The rules come from that: the old rows need a value, so a few column definitions can't be added this way.

A `NOT NULL` column needs a default that isn't `NULL`, or the old rows would break the rule at once:

```sql error
ALTER TABLE customer ADD COLUMN points INTEGER NOT NULL;
```

A `UNIQUE` or `PRIMARY KEY` column can't be added this way at all:

```sql error
ALTER TABLE customer ADD COLUMN member_no INTEGER UNIQUE;
```

And the default must be a fixed value, not something worked out when the row is written, such as the time now:

```sql error
ALTER TABLE customer ADD COLUMN created TEXT DEFAULT CURRENT_TIMESTAMP;
```

> [!TIP]
> For a `UNIQUE` column, add a plain column and then a `UNIQUE INDEX` on it (chapter 25). For "the time the row was made", add the column with no default, fill the old rows with an `UPDATE`, and let the program write the time for new rows.

## RENAME TO: a new name for a table

```sql
ALTER TABLE customer RENAME TO client;
SELECT name, city FROM client LIMIT 3;
```

The rename is more careful than it looks: every other table, view, index and trigger that names the table is rewritten to the new name. `orders` pointed at `customer`; look at how it is defined now (`sqlite_schema` is the table where the database keeps every definition):

```sql
SELECT sql FROM sqlite_schema WHERE name = 'orders';
```

Its foreign key now says `REFERENCES "client"(id)`. Let's put the old name back before we go on:

```sql
ALTER TABLE client RENAME TO customer;
```

## RENAME COLUMN

Say the shop wants "phone" to mean the shop's landline, and the customers' numbers to be called `mobile`. To show that views follow too, first make a view that uses the column:

```sql
CREATE VIEW contact AS SELECT name, phone FROM customer;
ALTER TABLE customer RENAME COLUMN phone TO mobile;
SELECT name, mobile FROM customer WHERE city = 'Phuket';
```

The view was rewritten with the column's new name:

```sql
SELECT sql FROM sqlite_schema WHERE name = 'contact';
```

> [!WARN]
> The database rewrites only what it keeps itself: tables, views, indexes, triggers. The SQL inside your **programs** is not changed. A program that still says `SELECT phone FROM customer` gets "no such column" the day after the rename. Search your code for the old name before you rename.

## DROP COLUMN

The email idea was dropped. Remove the column, and the data in it with it:

```sql
ALTER TABLE customer DROP COLUMN email;
SELECT * FROM customer LIMIT 3;
```

A column that something else depends on can't be dropped: the table's `PRIMARY KEY`, a `UNIQUE` column, a column with an index, a column in a foreign key, or one that a view, trigger or `CHECK` uses. Category names are `UNIQUE`:

```sql error
ALTER TABLE category DROP COLUMN name;
```

And the view `contact` still uses `mobile`:

```sql error
ALTER TABLE customer DROP COLUMN mobile;
```

Drop what depends on the column first (the view, the index), and then the column, if that is really what you want.

## What ALTER can't do, and the safe recipe

There is no `ALTER COLUMN` in SQLite. To change a column's type, add or remove `NOT NULL`, `CHECK`, `UNIQUE` or a foreign key, change a default, or change the primary key, you build the table again:

1. Turn foreign keys off (outside the transaction).
2. `BEGIN` a transaction, so that it all happens or none of it does.
3. Create the new table, as you want it, under a new name.
4. Copy the rows into it with `INSERT INTO ... SELECT`.
5. Drop the old table.
6. Rename the new table to the old name.
7. Make again the indexes, triggers and views the old table had.
8. Check the links with `PRAGMA foreign_key_check`, then `COMMIT`, and turn foreign keys back on.

Let's give `product` two rules it should always have had: a price above 0, and stock never below 0. Why turn foreign keys off? With them on, dropping `product` deletes its rows, and `order_item` still points at them:

```sql error
DROP TABLE product;
```

So, step 1, then steps 2 to 6 in one transaction:

```sql
PRAGMA foreign_keys = OFF;
```

```sql
BEGIN;
CREATE TABLE product_new (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  category_id INTEGER REFERENCES category(id),
  price       REAL NOT NULL CHECK (price > 0),
  stock       INTEGER NOT NULL DEFAULT 0 CHECK (stock >= 0),
  on_sale     INTEGER NOT NULL DEFAULT 1
);
INSERT INTO product_new (id, name, category_id, price, stock, on_sale)
  SELECT id, name, category_id, price, stock, on_sale FROM product;
DROP TABLE product;
ALTER TABLE product_new RENAME TO product;
```

`product` had no indexes, triggers or views of its own, so step 7 has nothing to do. Step 8: no broken links, so commit and turn the check back on:

```sql
PRAGMA foreign_key_check;
COMMIT;
PRAGMA foreign_keys = ON;
```

All 12 products came across, and the new rule holds:

```sql
SELECT COUNT(*) FROM product;
```

```sql error
UPDATE product SET stock = stock - 5 WHERE id = 3;
```

Orange Juice has 0 in stock, so taking 5 more would go below 0: refused.

> [!WARN]
> Keep the order: **new table first, rename it last**. If you renamed the old table first (`product` to `product_old`), the rename would carefully rewrite `order_item`'s foreign key to point at `product_old`, and when you dropped `product_old` the order items would point at a table that no longer exists.

> [!TIP]
> Before a rebuild, make a copy of the database file. The transaction protects you from a half-done change, but a copy also protects you from a change you got wrong.

> [!TRY]
> 1. Add a column `note TEXT` to `orders`, put "leave at the door" on order 15, and show orders 14 and 15.
> 2. Rename that column to `remark`, then drop it.
> 3. Rebuild `category` so that a name can't be empty text: `CHECK (name <> '')`. Use the recipe, and count the categories at the end.

```sql answer
ALTER TABLE orders ADD COLUMN note TEXT;
UPDATE orders SET note = 'leave at the door' WHERE id = 15;
SELECT * FROM orders WHERE id IN (14, 15);

ALTER TABLE orders RENAME COLUMN note TO remark;
ALTER TABLE orders DROP COLUMN remark;

PRAGMA foreign_keys = OFF;
BEGIN;
CREATE TABLE category_new (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE CHECK (name <> '')
);
INSERT INTO category_new (id, name) SELECT id, name FROM category;
DROP TABLE category;
ALTER TABLE category_new RENAME TO category;
PRAGMA foreign_key_check;
COMMIT;
PRAGMA foreign_keys = ON;
SELECT COUNT(*) FROM category;
```
