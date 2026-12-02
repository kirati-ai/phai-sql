# Window frames: running totals, moving averages, lag and lead

:: Choose exactly which rows a window function sees from each row: everything so far, the last three, the one before.

## A table of sales to work on

This chapter works on each order's total, again and again. To keep the examples short, we first save the totals of the orders that were not cancelled into a table of their own, `sale`, with `CREATE TABLE ... AS SELECT` (a new table made from a query's result). Chapter 30 shows a better way to keep a query: a view.

```sql
CREATE TABLE sale AS
SELECT o.id, o.customer_id, o.ordered, sum(oi.qty * oi.price) AS total
FROM orders AS o JOIN order_item AS oi ON oi.order_id = o.id
WHERE o.status <> 'cancelled'
GROUP BY o.id;

SELECT * FROM sale ORDER BY ordered;
```

13 orders: orders 5 and 14 were cancelled, so they aren't there.

## Running totals

A **running total** adds up everything from the first row to this one: the takings of the month so far, a bank balance after each transaction. With a window function it is just `sum()` with `ORDER BY` inside `OVER`:

```sql
SELECT id, ordered, total,
       sum(total) OVER (ORDER BY ordered) AS running_total
FROM sale
ORDER BY ordered;
```

Each row's `running_total` is its own total plus all the ones before it: 180, then 180 + 165 = 345, then 520, and so on up to 3210, the takings of all 13 orders.

Why does it add only up to this row, when in chapter 28 `avg(price) OVER ()` saw every row? Because of the **frame**. A frame is the part of the window that the function sees *from the current row*. When `OVER` has an `ORDER BY`, the frame starts at the first row and ends at the current row, so `sum()` becomes a running sum. Without `ORDER BY`, the frame is the whole window.

With `PARTITION BY`, the running total starts again for each group. Here is how much each customer has spent so far, order by order:

```sql
SELECT customer_id, id, ordered, total,
       sum(total) OVER (PARTITION BY customer_id ORDER BY ordered) AS customer_so_far
FROM sale
ORDER BY customer_id, ordered;
```

Customer 1 spent 180, then 355 after the second order, then 400; customer 7 has spent 865 in two orders.

## Choosing the frame: ROWS BETWEEN

You can say exactly which rows the frame holds with `ROWS BETWEEN start AND end`. The start and end can be:

| Written | Means |
|---|---|
| `UNBOUNDED PRECEDING` | the first row of the window |
| `n PRECEDING` | n rows before this one |
| `CURRENT ROW` | this row |
| `n FOLLOWING` | n rows after this one |
| `UNBOUNDED FOLLOWING` | the last row of the window |

A **moving average** of the last 3 orders evens out the ups and downs, to show where the takings are heading. The frame is "2 rows before, up to this row":

```sql
SELECT id, ordered, total,
       count(*) OVER (ORDER BY ordered ROWS BETWEEN 2 PRECEDING AND CURRENT ROW) AS n,
       round(avg(total) OVER (ORDER BY ordered ROWS BETWEEN 2 PRECEDING AND CURRENT ROW), 2) AS avg_last_3
FROM sale
ORDER BY ordered;
```

`n` shows how many rows were in the frame: the first order has only itself (1), the second has 2, and from the third on there are always 3. When order 10 comes in at only 45 baht, the average of the last three drops from 371.67 to 308.33.

> [!WARN]
> Near the start, a frame holds fewer rows than you asked for, as the first two rows here show. A "3-order average" on the first row is really the average of one order. If that would mislead, show `count(*)` beside it as here, or leave those rows out.

## The default frame and the last_value() trap

`first_value(x)` gives `x` from the first row of the frame, `last_value(x)` from its last row. Try to find the cheapest and the dearest product:

```sql
SELECT name, price,
       first_value(name) OVER (ORDER BY price, name) AS cheapest,
       last_value(name)  OVER (ORDER BY price, name) AS dearest
FROM product
ORDER BY price, name;
```

`cheapest` is right, Pen on every row. But `dearest` is each row's own name! This is the trap beginners fall into most with windows: with `ORDER BY` in `OVER`, the default frame ends **at the current row**, so the last row of the frame is the current row itself. The fix is to say the frame should run to the end of the window:

```sql
SELECT name, price,
       last_value(name) OVER (ORDER BY price, name
                              ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS dearest
FROM product
ORDER BY price, name;
```

Now every row says Cashew Nuts.

`nth_value(x, n)` gives `x` from row `n` of the frame. With the same whole-window frame, it can find the second cheapest product of each category; `first_value` here needs no frame, because the first row is always in the default frame:

```sql
SELECT category_id, name, price,
       first_value(name)  OVER (PARTITION BY category_id ORDER BY price) AS cheapest,
       nth_value(name, 2) OVER (PARTITION BY category_id ORDER BY price
                                ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS second
FROM product
ORDER BY category_id, price;
```

## lag() and lead(): the row before, the row after

`lag(x)` gives `x` from the row before this one, `lead(x)` from the row after. They don't use the frame; they just step back or forward in the window's order. That makes "how much has it changed since last time?" easy:

```sql
SELECT id, ordered, total,
       lag(total)  OVER (ORDER BY ordered) AS previous,
       total - lag(total) OVER (ORDER BY ordered) AS change,
       lead(ordered) OVER (ORDER BY ordered) AS next_order
FROM sale
ORDER BY ordered;
```

The first row has no row before it, so `previous` is `NULL`, and `change` is `NULL` too (anything with `NULL` is `NULL`). The biggest fall is order 10, 445 baht less than order 9. The last row has no `next_order`.

`lag` takes two more arguments: how many rows back (1 if you leave it out) and what to give when there is no such row instead of `NULL`. With `PARTITION BY` it looks back only within the group, so it can tell how many days each customer waited between orders:

```sql
SELECT customer_id, id, ordered,
       lag(ordered) OVER (PARTITION BY customer_id ORDER BY ordered) AS before,
       julianday(ordered) - julianday(lag(ordered) OVER (PARTITION BY customer_id ORDER BY ordered)) AS days_between,
       lag(total, 1, 0) OVER (PARTITION BY customer_id ORDER BY ordered) AS before_total
FROM sale
ORDER BY customer_id, ordered;
```

Customer 1 came back after 10 days, then after 46. Each customer's first order has no `before`, and `before_total` shows 0, the value we asked for, instead of `NULL`.

## The WINDOW clause, RANGE and GROUPS

When several functions use the same window, writing it out again and again is long and easy to get wrong. Name it once in a `WINDOW` clause (after `HAVING`, before `ORDER BY`) and use the name after `OVER`:

```sql
SELECT id, ordered, total,
       count(*)   OVER last3 AS n,
       sum(total) OVER last3 AS sum_last_3,
       max(total) OVER last3 AS max_last_3
FROM sale
WINDOW last3 AS (ORDER BY ordered ROWS BETWEEN 2 PRECEDING AND CURRENT ROW)
ORDER BY ordered;
```

`ROWS` counts rows. There are two other ways to measure a frame:

- `RANGE` measures by the *value* of the `ORDER BY`. `RANGE BETWEEN 6 PRECEDING AND CURRENT ROW` means "rows whose value is at most 6 less than this row's". Ordered by the day number `julianday(ordered)`, that is "the 7 days up to and including today", however many orders those days hold.
- `GROUPS` counts groups of rows with the same `ORDER BY` value (peers) instead of single rows.

The orders and takings of the 7 days up to each order:

```sql
SELECT id, ordered, total,
       count(*)   OVER week AS orders_in_7_days,
       sum(total) OVER week AS total_in_7_days
FROM sale
WINDOW week AS (ORDER BY julianday(ordered) RANGE BETWEEN 6 PRECEDING AND CURRENT ROW)
ORDER BY ordered;
```

Order 8 (15 October) sees order 7 from 5 days before, so 2 orders, 625 baht. Order 3 (12 September) is exactly 7 days after order 2, just outside the frame, so it sees only itself.

The difference shows when the `ORDER BY` has ties. Highlighter and Potato Chips both cost 25:

```sql
SELECT name, price,
       sum(price) OVER (ORDER BY price, id ROWS UNBOUNDED PRECEDING) AS rows_sum,
       sum(price) OVER (ORDER BY price RANGE UNBOUNDED PRECEDING) AS range_sum,
       count(*)   OVER (ORDER BY price GROUPS BETWEEN 1 PRECEDING AND 1 FOLLOWING) AS near_prices
FROM product
ORDER BY price, id;
```

(`ROWS UNBOUNDED PRECEDING` is short for "from the first row to this one".) With `ROWS`, Potato Chips' running sum is 40 and Highlighter's is 65, one row at a time. With `RANGE`, both get 65: rows of the same price are peers, and a peer is always in the frame with the current row. This is also the default frame: when you write only `ORDER BY`, you get `RANGE BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW`. `near_prices` counts the products in this price group and the price groups either side: Pen sees itself and the two at 25, 3 in all.

> [!TIP]
> A running total over a column with ties (say, several orders on the same day) gives the tied rows the same total, because of the default `RANGE`. If you want it to grow row by row, write `ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW` and add something that can't tie, such as `id`, to the `ORDER BY`.

> [!TRY]
> 1. Show each customer in the order they joined, with how many members the shop had after each one joined.
> 2. For each order in `sale`, show the total of the same customer's previous order.
> 3. For each order in `sale`, add up its total and the total of the order just before it.

```sql answer
SELECT name, joined, count(*) OVER (ORDER BY joined) AS members_so_far
FROM customer
ORDER BY joined;

SELECT customer_id, id, ordered, total,
       lag(total) OVER (PARTITION BY customer_id ORDER BY ordered) AS previous_total
FROM sale
ORDER BY customer_id, ordered;

SELECT id, ordered, total,
       sum(total) OVER (ORDER BY ordered ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) AS last_two
FROM sale
ORDER BY ordered;
```
