# WHERE: only the rows you want

:: Filter a table's rows with a condition: comparisons, text, numbers and dates.

## Filtering rows with WHERE

`SELECT` on its own gives every row of a table. Most of the time you want only some of them: products over 50 baht, customers in Bangkok, orders from November. That is what `WHERE` is for. It comes after `FROM`, followed by a **condition** (a test each row either passes or not):

```sql
SELECT name, price FROM product WHERE price > 50;
```

The shop has 12 products; 5 of them cost more than 50 baht, and only those 5 come out.

How does it work? The database takes the rows one by one and works out the condition for each. A row for which the condition is true stays; any other row is dropped. You can see the condition's answer for yourself by putting it after `SELECT`: true is `1`, false is `0`:

```sql
SELECT name, price, price > 50 FROM product;
```

The rows with `1` in the last column are exactly the 5 rows of the first example.

> [!NOTE]
> The order of the parts is fixed: `SELECT` ... `FROM` ... `WHERE` .... The condition may use any column of the table, even one that isn't in the `SELECT` list.

## Comparison operators

| Operator | Means | Example |
|---|---|---|
| `=` | equal to | `stock = 0` |
| `<>` or `!=` | not equal to | `status <> 'paid'` |
| `<` | less than | `price < 50` |
| `>` | greater than | `price > 50` |
| `<=` | less than or equal to | `price <= 30` |
| `>=` | greater than or equal to | `stock >= 100` |

Products that are out of stock:

```sql
SELECT name, stock FROM product WHERE stock = 0;
```

Orders that are not `paid` (here: shipped or cancelled). `<>` and `!=` mean the same; `<>` is the standard SQL spelling, `!=` the one many programming languages use:

```sql
SELECT id, customer_id, status FROM orders WHERE status <> 'paid';
```

```sql
SELECT id, customer_id, status FROM orders WHERE status != 'paid';
```

Both give the same 7 orders. "Less than or equal to" keeps the value itself: `price <= 30` includes the 30-baht notebook:

```sql
SELECT name, price FROM product WHERE price <= 30;
```

The column you test needn't be in the result. Here we test `category_id` but show only the names (category 4 is `Stationery`):

```sql
SELECT name FROM product WHERE category_id = 4;
```

## Text goes in single quotes

A number is written as it is: `50`, `0`, `12.5`. Text is written between **single quotes**: `'Bangkok'`, `'paid'`. The quotes tell the database "this is a value, not a name":

```sql
SELECT name, city FROM customer WHERE city = 'Bangkok';
```

Leave the quotes out and the database takes the word for the name of a column, which doesn't exist:

```sql error
SELECT name, city FROM customer WHERE city = Bangkok;
```

**Comparing text with `=` is exact, capitals included.** `'bangkok'` with a small b is not `'Bangkok'`, so this finds nobody:

```sql
SELECT name, city FROM customer WHERE city = 'bangkok';
```

Spaces count too: `'Bangkok '` with a space at the end isn't `'Bangkok'` either. Chapter 5 shows `LIKE`, which ignores capitals.

What about double quotes? In SQL, double quotes are for *names* (of columns and tables), not for text. SQLite and phai-sql forgive `"Bangkok"` when there is no column of that name, but that only hides the mistake until the day the word is also a column's name. Here `"city"` is the column `city`, compared with itself, so every row passes:

```sql
SELECT name, city FROM customer WHERE city = "city";
```

All 10 customers come out, not one whose city is the word "city".

> [!WARN]
> Text always goes in single quotes: `'Bangkok'`. Double quotes are for names only.

## Comparing dates

The shop keeps its dates as text in the form `'YYYY-MM-DD'` (year, month, day, with leading zeros): `'2026-09-02'`. Written this way, dates sort and compare correctly as plain text, because the year comes first, then the month, then the day. So `<`, `>` and `=` work on them just as on numbers.

Orders from 1 November 2026 on:

```sql
SELECT id, ordered, status FROM orders WHERE ordered >= '2026-11-01';
```

Customers who joined before 2026:

```sql
SELECT name, joined FROM customer WHERE joined < '2026-01-01';
```

That gives 5 orders and 6 customers. Chapter 8 tells the whole story of dates.

## Numbers and text are not the same

The number `10` and the text `'10'` look alike, but the database compares them differently. Numbers are compared by size. Text is compared character by character from the left, the way a dictionary orders words:

```sql
SELECT 10 < 9, '10' < '9', '2026-09-02' < '2026-10-01', '2/9/2026' < '10/1/2026';
```

- `10 < 9` is false (`0`), as you would expect.
- `'10' < '9'` is true (`1`): as text, `'1'` comes before `'9'`, so `'10'` is "smaller", just as "apple" comes before "banana".
- `'2026-09-02' < '2026-10-01'` is true: in `YYYY-MM-DD` form, text order is date order.
- `'2/9/2026' < '10/1/2026'` is false, though 2 September comes before 1 October: text order looks at `'2'` and `'1'` first. **That is why dates are kept as `YYYY-MM-DD`**.

A number and a piece of text are never equal by themselves, even when they look the same:

```sql
SELECT 100 = 100, 100 = '100', 100 = 100.0;
```

`100 = '100'` is false. `100 = 100.0` is true: both are numbers, with the same value.

A column is different. `price` is declared as a number (`REAL`), so when you compare it with text, the database first turns the text into a number. This works, but it's better to write numbers without quotes:

```sql
SELECT name, price FROM product WHERE price > '100';
```

> [!TIP]
> Write a number as a number (`100`), text in single quotes (`'Bangkok'`), and a date as text in `'YYYY-MM-DD'` form. Keep a column of numbers as a number type: a price kept as text would sort `'100'` before `'9'`.

> [!TRY]
> 1. Show the products with fewer than 20 left in stock (`stock`).
> 2. Show the name and phone of the customers who live in `Chiang Mai`.
> 3. Show the orders that were `cancelled`.
> 4. Show the customers who joined in 2026 or later.

```sql answer
SELECT name, stock FROM product WHERE stock < 20;
SELECT name, phone FROM customer WHERE city = 'Chiang Mai';
SELECT * FROM orders WHERE status = 'cancelled';
SELECT name, joined FROM customer WHERE joined >= '2026-01-01';
```
