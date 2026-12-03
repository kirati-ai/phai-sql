# CASE: a value chosen by conditions

:: If it's like this, give this; if it's like that, give that. In SELECT, in ORDER BY and inside aggregates.

## CASE WHEN: if... then...

Often we want a value that depends on a condition: products put into price bands, cheap, medium and expensive, say. `CASE` does it in one statement:

```sql
SELECT name, price,
       CASE
         WHEN price < 30  THEN 'cheap'
         WHEN price < 100 THEN 'medium'
         ELSE 'expensive'
       END AS price_band
FROM product
ORDER BY price, id;
```

The database reads the `WHEN`s one at a time, top to bottom. The **first** one that is true gives the value after its `THEN`, and it stops there. When none is true, you get the value after `ELSE`. It always ends with `END`.

So the order of the `WHEN`s matters. `Pen`, at 15 baht, fits both `price < 30` and `price < 100`, but gets `cheap`, because the first one is true first.

Without `ELSE`, a row that fits no `WHEN` gets `NULL`:

```sql
SELECT name, stock,
       CASE
         WHEN stock = 0 THEN 'out of stock'
         WHEN stock < 20 THEN 'low'
       END AS warning
FROM product
ORDER BY stock, id;
```

2 products are out of stock and 2 are low; the rest get `NULL`: nothing to warn about.

## CASE x WHEN: comparing one value

When every condition compares the same column with different values, there is a short form: the column goes after `CASE`, and each `WHEN` takes just a value:

```sql
SELECT id, status,
       CASE status
         WHEN 'paid'      THEN 'pack it'
         WHEN 'shipped'   THEN 'done'
         WHEN 'cancelled' THEN 'refund?'
       END AS todo
FROM orders
WHERE id <= 6;
```

`CASE status WHEN 'paid'` is `CASE WHEN status = 'paid'`. The short form only compares with "equals"; for `<`, `LIKE`, `IS NULL` or several columns, use the full form.

> [!WARN]
> `CASE phone WHEN NULL THEN ...` is never true: the short form compares with `=`, and `NULL = NULL` is `NULL`, not true (chapter 5). To test for `NULL`, use the full form: `CASE WHEN phone IS NULL THEN ...`.

## CASE in ORDER BY: an order of your own

Statuses in alphabetical order come out `cancelled`, `paid`, `shipped`, which isn't the order of the work. The shop wants the orders to pack (`paid`) first, then the shipped ones, and the cancelled ones last. Turn each status into a number with `CASE`, and sort by that number:

```sql
SELECT id, ordered, status
FROM orders
ORDER BY CASE status
           WHEN 'paid'    THEN 1
           WHEN 'shipped' THEN 2
           ELSE 3
         END,
         ordered;
```

The 8 `paid` orders come first (by date within the group), then the 5 `shipped`, and the 2 `cancelled` last. The number itself needn't be in the result.

## CASE inside aggregates: counting by condition in one row

Chapter 10 counted the orders of each status with `GROUP BY status`, one row per status. To see every status as a *column* in one row, put `CASE` inside an aggregate:

```sql
SELECT count(*) AS all_orders,
       sum(CASE WHEN status = 'paid'      THEN 1 ELSE 0 END) AS paid,
       sum(CASE WHEN status = 'shipped'   THEN 1 ELSE 0 END) AS shipped,
       sum(CASE WHEN status = 'cancelled' THEN 1 ELSE 0 END) AS cancelled
FROM orders;
```

Each row gives 1 when its status matches and 0 when it doesn't, so the sum is the number of matching rows: 15 orders, split into 8, 5 and 2.

With `GROUP BY` it makes a cross table. For each month, the number of orders by status, and the sales of orders not cancelled:

```sql
SELECT strftime('%Y-%m', o.ordered) AS month,
       count(DISTINCT CASE WHEN o.status = 'paid'    THEN o.id END) AS paid,
       count(DISTINCT CASE WHEN o.status = 'shipped' THEN o.id END) AS shipped,
       sum(CASE WHEN o.status <> 'cancelled' THEN i.qty * i.price ELSE 0 END) AS sales
FROM orders o
JOIN order_item i ON i.order_id = o.id
GROUP BY month;
```

A `CASE` without `ELSE` gives `NULL` for rows that don't match, and `count` skips `NULL`, so it counts only the orders of that status (`DISTINCT` because one order has several lines). The sales match chapter 10's: 820, 1,450 and 940 baht.

> [!TIP]
> In SQLite and Phai SQL a condition is worth 1 (true) or 0 (false), so `sum(status = 'paid')` gives the same as `sum(CASE WHEN status = 'paid' THEN 1 ELSE 0 END)`. The `CASE` form works in every database, though.

## coalesce, nullif and iif

These three are short `CASE`s used so often that they have names of their own.

**`coalesce(a, b, ...)`** gives the first value that isn't `NULL`. Use it to put something readable where there is nothing:

```sql
SELECT name, coalesce(phone, '(no phone)') AS phone
FROM customer
WHERE city IN ('Bangkok', 'Phuket');
```

`Anan Wongsa` and `Siriporn Kaewdee` have no number, so they get `(no phone)` instead of `NULL`. It is the same as `CASE WHEN phone IS NOT NULL THEN phone ELSE '(no phone)' END`.

**`nullif(a, b)`** is the other way round: `NULL` when `a` equals `b`, otherwise `a`. Its most common use is **avoiding division by zero**. How many times its stock left has each product sold? The products out of stock have a `stock` of 0:

```sql
SELECT p.name, p.stock,
       coalesce(sum(i.qty), 0) AS sold,
       round(1.0 * coalesce(sum(i.qty), 0) / nullif(p.stock, 0), 2) AS sold_per_stock
FROM product p
LEFT JOIN order_item i ON i.product_id = p.id
GROUP BY p.id, p.name, p.stock
ORDER BY p.id;
```

`nullif(p.stock, 0)` turns 0 into `NULL`, and dividing by `NULL` gives `NULL` instead of breaking: `Orange Juice` and `Highlighter` get `NULL` ("can't be worked out"). `coalesce(sum(i.qty), 0)` gives `Highlighter`, never sold, a 0 instead of `NULL` (as chapter 9 said), and `1.0 *` makes the division give decimals.

> [!NOTE]
> SQLite and Phai SQL already give `NULL` for a division by zero, with no error, but many other databases stop with a "division by zero" error. Make `nullif` a habit: the statement works everywhere, and the reader sees that zero was thought of.

**`iif(condition, value if true, value if not)`** is a `CASE WHEN ... THEN ... ELSE ... END` with one condition, written shorter:

```sql
SELECT name, stock, iif(stock > 0, 'in stock', 'sold out') AS shelf
FROM product
WHERE category_id = 1;
```

`iif` is in SQLite (since 3.32) and Phai SQL, and SQL Server has one of the same name; some other databases haven't. For SQL that has to move, use `CASE`.

> [!TRY]
> 1. Show every customer's name with `'has phone'` or `'no phone'` (with `CASE` or `iif`).
> 2. For each customer (`customer_id`), how many orders are paid and how many cancelled, in one row.
> 3. Show every product, the ones out of stock (`stock = 0`) first, the rest by name.

```sql answer
SELECT name, iif(phone IS NULL, 'no phone', 'has phone') AS phone FROM customer;
SELECT customer_id, sum(CASE WHEN status = 'paid' THEN 1 ELSE 0 END) AS paid, sum(CASE WHEN status = 'cancelled' THEN 1 ELSE 0 END) AS cancelled FROM orders GROUP BY customer_id;
SELECT name, stock FROM product ORDER BY CASE WHEN stock = 0 THEN 0 ELSE 1 END, name;
```
