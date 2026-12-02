# Window functions

:: Work out over a group of rows, as GROUP BY does, yet keep every row: rankings, shares of a total, the best of each group.

## GROUP BY folds rows; OVER keeps them

Chapter 10's `GROUP BY` folds the rows of each group into one. Ask for the average price of each category and you get 4 rows, one per category; the products themselves are gone:

```sql
SELECT category_id, count(*) AS products, avg(price) AS avg_price
FROM product
GROUP BY category_id;
```

Often you want both at once: each product, *and* a figure worked out over many rows beside it, such as "how far is this price from the average?". That is what a **window function** does. Put `OVER (...)` after a function like `avg()` and it no longer folds rows: it works over a "window" of rows and writes the answer on every row.

`OVER ()` with nothing inside means the window is the whole result:

```sql
SELECT name, price, avg(price) OVER () AS avg_all, price - avg(price) OVER () AS diff
FROM product
ORDER BY id;
```

All 12 products are still there. Each has the average of all 12, 57.5, beside it, and `diff` shows how far it is from the average: Cashew Nuts is 92.5 above it, Pen 42.5 below.

Every aggregate you know, `count`, `sum`, `avg`, `min`, `max`, works as a window function once it has `OVER`.

## PARTITION BY: a window for each group

`PARTITION BY` splits the rows into groups, as `GROUP BY` does, but again keeps every row. Each row sees only the rows of its own group:

```sql
SELECT name, category_id, price,
       count(*)   OVER (PARTITION BY category_id) AS in_category,
       avg(price) OVER (PARTITION BY category_id) AS category_avg
FROM product
ORDER BY category_id, id;
```

Coffee, Green Tea and Orange Juice (category 1) each see the 3 drinks, with their average of about 46.67; Croissant, Banana Bread and Cheesecake see the bakery's average of about 71.67, and so on. These are the same numbers as the `GROUP BY` above, now written beside each product.

> [!NOTE]
> The `ORDER BY` at the end of the statement only sorts what comes out. It has nothing to do with the windows: a window decides which rows a function sees, not the order the result is shown in.

## ORDER BY inside OVER: numbering and ranking

Put `ORDER BY` inside `OVER` and the rows of the window are lined up in that order. Now functions that number rows make sense. `row_number()` gives 1, 2, 3, ... in that order:

```sql
SELECT name, price, row_number() OVER (ORDER BY price DESC, name) AS place
FROM product
ORDER BY place;
```

Cashew Nuts, the dearest, is 1; Pen, the cheapest, is 12.

> [!TIP]
> Highlighter and Potato Chips cost the same, 25. If the `ORDER BY` inside `OVER` were only `price DESC`, which of them came first would be left to chance, and could change one day. That is why `name` is there too, to settle ties. When you number rows, always order by something that cannot tie (add `id` or `name` at the end).

When ties should share a place, as in a contest, there are three ways to number. See them side by side:

```sql
SELECT name, price,
       row_number() OVER (ORDER BY price, name) AS row_number,
       rank()       OVER (ORDER BY price) AS rank,
       dense_rank() OVER (ORDER BY price) AS dense_rank
FROM product
ORDER BY price, name;
```

- `row_number()` never repeats: Highlighter is 2, Potato Chips 3, even though they cost the same.
- `rank()` gives ties the same place, then skips: both are 2, and Notebook after them is **4**, as in a race where two people share second place and nobody comes third.
- `dense_rank()` gives ties the same place but doesn't skip: both are 2, and Notebook is **3**. The last product's `dense_rank` is 11, because there are 11 different prices.

`ntile(n)` shares the rows out into `n` groups as evenly as it can, in order. `ntile(4)` splits the products into quarters by price:

```sql
SELECT name, price, ntile(4) OVER (ORDER BY price, name) AS quarter
FROM product
ORDER BY price, name;
```

12 products in 4 groups make 3 to a group: quarter 1 is the cheapest three, quarter 4 the dearest three.

`PARTITION BY` and `ORDER BY` can go together in the same `OVER`: numbering starts again at 1 in each group. Here is each product's place within its own category, by price:

```sql
SELECT category_id, name, price,
       row_number() OVER (PARTITION BY category_id ORDER BY price DESC) AS place_in_category
FROM product
ORDER BY category_id, place_in_category;
```

## Windows are worked out after WHERE and GROUP BY

A statement works in this order: `FROM`, then `WHERE`, then `GROUP BY` and `HAVING`, and only then the window functions in `SELECT`, and last `ORDER BY`. So `WHERE` cannot use a window function: when `WHERE` runs, the window has not been worked out yet:

```sql error
SELECT name, price
FROM product
WHERE row_number() OVER (ORDER BY price DESC) <= 3;
```

The way out is a CTE (chapter 26): work out the numbers in one step, then pick rows from it in the next:

```sql
WITH numbered AS (
  SELECT name, price, row_number() OVER (ORDER BY price DESC, name) AS place
  FROM product
)
SELECT name, price, place FROM numbered
WHERE place <= 3
ORDER BY place;
```

Coming after `GROUP BY` has a good side, though: a window function can rank groups that `GROUP BY` has just made. Here each order's total is ranked from the biggest down:

```sql
SELECT o.id, o.ordered, sum(oi.qty * oi.price) AS total,
       rank() OVER (ORDER BY sum(oi.qty * oi.price) DESC) AS place
FROM orders AS o JOIN order_item AS oi ON oi.order_id = o.id
GROUP BY o.id
ORDER BY place, o.id;
```

Order 9 is the biggest, 490 baht. Orders 4 and 11 both come to 300 and share 4th place, so the next is 6th; orders 3 and 12 share 9th at 175, and the next is 11th. `rank()` does exactly what a contest does.

## The best seller of each category

"The best *one* of each group" (the top seller of each category, the latest order of each customer) is one of the commonest questions in real work, and window functions answer it neatly. First, how many of each product sold:

```sql
SELECT p.category_id, p.name, sum(oi.qty) AS sold
FROM product AS p JOIN order_item AS oi ON oi.product_id = p.id
GROUP BY p.id
ORDER BY p.category_id, sold DESC;
```

11 rows: Highlighter has never sold, so the `JOIN` leaves it out. Now three steps in a CTE: add up sales, rank them within each category, keep those ranked 1:

```sql
WITH sales AS (
  SELECT p.category_id, p.name, sum(oi.qty) AS sold
  FROM product AS p JOIN order_item AS oi ON oi.product_id = p.id
  GROUP BY p.id
),
ranked AS (
  SELECT category_id, name, sold,
         rank() OVER (PARTITION BY category_id ORDER BY sold DESC) AS place
  FROM sales
)
SELECT c.name AS category, r.name AS best_seller, r.sold
FROM ranked AS r JOIN category AS c ON c.id = r.category_id
WHERE r.place = 1
ORDER BY c.id;
```

Coffee leads the drinks with 7, Croissant the bakery with 6, Potato Chips the snacks with 11, and Pen the stationery with 35.

> [!TIP]
> Choose the numbering by what you want when there is a tie. `rank()` (or `dense_rank()`) with `place = 1` gives *every* product that shares first place, so a category might show two rows. `row_number()` gives exactly one row per category, but which of the tied ones is left to your `ORDER BY`. For "the top 3 of each group" use `place <= 3` the same way.

> [!TRY]
> 1. Give every customer a member number, 1, 2, 3, ... in the order they joined (`joined`).
> 2. Show each order's total and its place among all orders, the biggest first, with tied orders sharing a place.
> 3. Show the two cheapest products of each category (if prices tie, the name decides).

```sql answer
SELECT name, joined, row_number() OVER (ORDER BY joined, id) AS member_no
FROM customer
ORDER BY member_no;

SELECT o.id, sum(oi.qty * oi.price) AS total,
       rank() OVER (ORDER BY sum(oi.qty * oi.price) DESC) AS place
FROM orders AS o JOIN order_item AS oi ON oi.order_id = o.id
GROUP BY o.id
ORDER BY place, o.id;

WITH ranked AS (
  SELECT category_id, name, price,
         row_number() OVER (PARTITION BY category_id ORDER BY price, name) AS place
  FROM product
)
SELECT category_id, name, price FROM ranked
WHERE place <= 2
ORDER BY category_id, place;
```
