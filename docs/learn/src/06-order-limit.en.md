# ORDER BY and LIMIT

:: Put the rows in the order you want, and take only the first few: top lists and pages.

## Without ORDER BY, there is no promised order

So far, the rows have come out in the order of `id`, the order they were put in:

```sql
SELECT name, city FROM customer;
```

That is a habit of the database, **not a promise**. A table is a heap of rows with no order of its own. The database hands them over in whatever order is quickest for it, and that order may change when the data grows, when an index is added, or in another database program. If the order matters, say so with `ORDER BY`.

> [!WARN]
> Never rely on the order of rows from a `SELECT` without `ORDER BY`, however steady it looks. It can change one day without a word.

## ORDER BY: small to large, or large to small

`ORDER BY` comes after `FROM` (and after `WHERE`, if there is one), followed by the column to sort by. Products from cheapest to dearest:

```sql
SELECT name, price FROM product ORDER BY price;
```

That is **ascending** order (`ASC`, small to large), the default, so `ASC` needn't be written. For **descending** (large to small), add `DESC`:

```sql
SELECT name, price FROM product ORDER BY price DESC;
```

Text sorts in alphabetical order, and dates in `YYYY-MM-DD` form sort from old to new. Customers by name, and then the newest members first:

```sql
SELECT name, city FROM customer ORDER BY name;
```

```sql
SELECT name, joined FROM customer ORDER BY joined DESC;
```

With `WHERE`, the order of the parts is `SELECT` ... `FROM` ... `WHERE` ... `ORDER BY`: first the rows are chosen, then sorted. Products in stock, those with the fewest left first:

```sql
SELECT name, price, stock FROM product WHERE stock > 0 ORDER BY stock;
```

## Sorting by several columns

Several customers live in the same city. To sort by city, and within each city by joining date, newest first, list the columns separated by commas. Each column gets its own `ASC` or `DESC`:

```sql
SELECT name, city, joined FROM customer ORDER BY city, joined DESC;
```

The second column only decides between rows whose first column is the same: the 4 Bangkok customers come first (`B` is first in the alphabet), and among them, the newest member, Lalita, leads.

Products by category, and the dearest first within each category:

```sql
SELECT name, category_id, price FROM product ORDER BY category_id, price DESC;
```

One thing to know about sorting text: capital letters come before small ones. `'Zebra'` sorts before `'apple'`, because in the computer's table of characters every capital comes before every small letter. The shop's names all start with a capital, so it doesn't show here, but it will in your own data:

```sql
SELECT 'apple' < 'Banana', 'Zebra' < 'apple';
```

Thai text has its own story of order, told in chapter 33.

## Sorting by a calculation, or by a name you give it

`ORDER BY` may sort by a calculation, not only a column. The value of each product's stock (price times quantity), the largest first:

```sql
SELECT name, price, stock, price * stock FROM product ORDER BY price * stock DESC;
```

Writing the calculation twice is tiresome. Give it a name with `AS` after `SELECT`, and sort by that name (chapter 7 tells more about `AS`):

```sql
SELECT name, price * stock AS stock_value FROM product ORDER BY stock_value DESC;
```

You may also sort by the **position** of a column in the `SELECT` list: `ORDER BY 2 DESC, 1` is "by the second column, large to small, then by the first". It is short, but it breaks quietly when someone changes the list, so names are safer:

```sql
SELECT name, price FROM product ORDER BY 2 DESC, 1;
```

## Where NULL goes: NULLS FIRST and NULLS LAST

In SQLite and phai-sql, `NULL` counts as smaller than any value, so it comes first in ascending order and last in descending. The 2 customers without a phone lead the list:

```sql
SELECT name, phone FROM customer ORDER BY phone;
```

`NULLS LAST` and `NULLS FIRST` after the column say where `NULL` goes, whatever the direction:

```sql
SELECT name, phone FROM customer ORDER BY phone NULLS LAST;
```

```sql
SELECT name, phone FROM customer ORDER BY phone DESC NULLS FIRST;
```

> [!NOTE]
> Not every database puts `NULL` in the same place when you don't say: some put it last in ascending order. Writing `NULLS FIRST` or `NULLS LAST` makes the order the same everywhere.

## LIMIT and OFFSET: the first few rows, and pages

`LIMIT n` keeps only the first `n` rows of the result. With `ORDER BY`, that makes a top list: the 3 dearest products:

```sql
SELECT name, price FROM product ORDER BY price DESC LIMIT 3;
```

`LIMIT` cuts *after* sorting, so "the 3 dearest" really is the 3 dearest. Without `ORDER BY`, `LIMIT 3` gives "some 3 rows", whichever came first.

**Ties.** Two products cost 25 baht. The 2 cheapest products:

```sql
SELECT name, price FROM product ORDER BY price LIMIT 2;
```

`Pen` is certain, but which of the two 25-baht products comes second is not promised: by price alone, they are equal. Add a column that settles ties, such as the name, and the answer is always the same:

```sql
SELECT name, price FROM product ORDER BY price, name LIMIT 2;
```

`OFFSET m` skips the first `m` rows. Together they make **pages**: a website showing 4 products a page shows page 1 with `LIMIT 4`, page 2 with `LIMIT 4 OFFSET 4`, page 3 with `LIMIT 4 OFFSET 8`. In general, page `p` is `OFFSET (p - 1) * 4`:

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

The shop has 12 products, so page 4 is empty: that is how a program knows the last page has passed.

> [!WARN]
> Pages need an `ORDER BY` that settles every tie (here `id`, which never repeats). Without it, a row can show up on two pages, or on none.

> [!TRY]
> 1. Show the 5 cheapest products.
> 2. Show the customers sorted by city, and within each city by name.
> 3. Show the 3 most recent orders.
> 4. Sort the products by name and show the second page, 4 products a page.

```sql answer
SELECT name, price FROM product ORDER BY price, name LIMIT 5;
SELECT name, city FROM customer ORDER BY city, name;
SELECT id, customer_id, ordered FROM orders ORDER BY ordered DESC LIMIT 3;
SELECT name FROM product ORDER BY name LIMIT 4 OFFSET 4;
```
