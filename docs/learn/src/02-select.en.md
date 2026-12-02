# SELECT: reading a table

:: SQL's most used statement: the columns you want, from a table.

## Choosing columns

`SELECT` reads data. After `SELECT` come the columns you want, separated by commas; after `FROM`, the table:

```sql
SELECT name, city FROM customer;
```

The columns come out in the order you write them, so you can put them in any order you like:

```sql
SELECT city, name FROM customer;
```

## Every column with *

`*` means "every column", in the table's own order:

```sql
SELECT * FROM category;
```

> [!TIP]
> `SELECT *` is handy while you look around. In a real program, name the columns: the statement then says what it uses, and when the table gets a new column one day, the program still gets what it got before.

## Repeated rows away with DISTINCT

Several customers live in the same city. To see only which cities there are, put `DISTINCT` after `SELECT`:

```sql
SELECT city FROM customer;
```

```sql
SELECT DISTINCT city FROM customer;
```

`DISTINCT` looks at the whole row: with several columns, a row goes only when every column repeats:

```sql
SELECT DISTINCT customer_id, status FROM orders;
```

## SELECT without a table

`SELECT` can just work something out, with no `FROM`, like a calculator:

```sql
SELECT 7 * 6, 'hello', 10 / 4, 10 / 4.0;
```

`10 / 4` gives `2`: a whole number divided by a whole number gives a whole number (the rest is dropped). For a fraction, give one of them a decimal point: `10 / 4.0`.

## Writing SQL that reads well

- SQL's words don't care about capitals: `select`, `SELECT` and `Select` are the same word. The custom is SQL's words in capitals and the names of tables and columns in small letters, so they stand apart.
- Break lines and add spaces as you like; the database ignores them. Long statements read better one part to a line.
- End a statement with `;`. Several statements one after another must be separated by `;`.
- Text after `--` to the end of the line is a **comment**: the database skips it; it is there for people.

```sql
-- Every customer: the name and the phone
SELECT
  name,
  phone      -- some have none (shown as NULL)
FROM customer;
```

`NULL` in a result means "no value" or "unknown". It is not zero and not empty text; chapter 5 tells its story.

## When you mistype

Mistype a column or a table and the database says it doesn't know that name:

```sql error
SELECT nmae FROM customer;
```

```sql error
SELECT name FROM customers;
```

Read the error: it says exactly which name is wrong. Here the table is `customer`, without an s.

> [!TRY]
> 1. Show the name (`name`) and the price (`price`) of every product.
> 2. Show the statuses (`status`) of the orders, each one once.
> 3. Work out what 3 items at 55 baht come to, without a table.

```sql answer
SELECT name, price FROM product;
SELECT DISTINCT status FROM orders;
SELECT 55 * 3;
```
