# Calculations and functions

:: Work out new values from the columns: arithmetic, names for results, joining text, and the functions for text and numbers.

## Arithmetic

After `SELECT` you can write not only columns but **expressions** (calculations) on them. Each order line has a quantity (`qty`) and a price; their product is what the line costs:

```sql
SELECT order_id, product_id, qty, price, qty * price FROM order_item WHERE order_id <= 3 ORDER BY order_id, product_id;
```

The calculation is done for each row, and the table itself doesn't change. The operators:

| Operator | Means | `7` and `2` give |
|---|---|---|
| `+` | add | `9` |
| `-` | subtract | `5` |
| `*` | multiply | `14` |
| `/` | divide | `3` (!) |
| `%` | remainder after dividing | `1` |

```sql
SELECT 7 + 2, 7 - 2, 7 * 2, 7 / 2, 7 % 2, 7.0 / 2, -7 / 2, -7 % 2;
```

As chapter 2 showed, **a whole number divided by a whole number gives a whole number**: `7 / 2` is `3`, the rest dropped (towards zero, so `-7 / 2` is `-3`). With a decimal point on either side, `7.0 / 2`, you get `3.5`.

`/` and `%` together are handy: how many full boxes of 12 does each product's stock fill, and how many are left over?

```sql
SELECT name, stock, stock / 12, stock % 12 FROM product WHERE stock > 0;
```

Whole-number division bites hardest with percentages. 30 out of 200 is 15%, yet `30 / 200 * 100` gives `0`: `30 / 200` is worked out first, and as whole numbers it is `0`. Multiplying first, `30 * 100 / 200`, gives `15`; making one number decimal, `30 * 100.0 / 200`, gives `15.0`. And dividing by zero gives `NULL`, not an error:

```sql
SELECT 30 / 200 * 100, 30 * 100 / 200, 30 * 100.0 / 200, 1 / 0;
```

> [!WARN]
> When both sides of `/` are whole numbers, the fraction is lost. For a percentage or an average, put a decimal point on one side (`100.0`), or multiply before you divide.

## AS: a name for a result column

A calculated column is named after its expression, `qty * price`, which reads poorly. `AS` gives it a name of your choosing (an **alias**):

```sql
SELECT order_id, qty * price AS line_total FROM order_item WHERE order_id <= 3 ORDER BY order_id, product_id;
```

`AS` works on ordinary columns too. A name with spaces or other unusual characters goes in double quotes, since it is a name (chapter 3). Thai VAT is 7%, so the price with VAT is the price times 1.07:

```sql
SELECT name AS product, price * 1.07 AS "price with VAT" FROM product WHERE category_id = 1;
```

The alias names the column of the result; it doesn't rename anything in the table. You can sort by it (`ORDER BY line_total`, as in chapter 6). SQLite and phai-sql let you use it in `WHERE` as well:

```sql
SELECT order_id, qty * price AS line_total FROM order_item WHERE line_total > 200;
```

Many other databases refuse that, because by the standard `WHERE` is worked out before the `SELECT` list. If your SQL may one day run elsewhere, write the calculation again in `WHERE`: `WHERE qty * price > 200`.

## Joining text with ||

`||` joins pieces of text into one (**concatenation**). A customer's name with the city in brackets:

```sql
SELECT name || ' (' || city || ')' AS who FROM customer;
```

Remember chapter 5: anything joined with `NULL` is `NULL`. Anan has no phone, so his whole line is gone:

```sql
SELECT name || ', tel. ' || phone AS contact FROM customer WHERE city = 'Bangkok';
```

`coalesce(phone, '-')` in place of `phone` would keep the line.

## Functions for text

A **function** takes values in brackets and gives one value back. The common ones for text:

| Function | Gives |
|---|---|
| `upper(t)`, `lower(t)` | the text in capitals, or in small letters |
| `length(t)` | how many characters |
| `substr(t, start, n)` | `n` characters from position `start` (the first character is 1) |
| `replace(t, a, b)` | the text with every `a` changed to `b` |
| `trim(t)`, `ltrim(t)`, `rtrim(t)` | the text without spaces at both ends, the left, the right |
| `instr(t, a)` | where `a` first appears in `t` (0 if it doesn't) |

```sql
SELECT upper(name), lower(name), length(name) FROM product WHERE category_id = 1;
```

`length` counts characters, not bytes: `'กาแฟ'` is 4 characters (ก า แ ฟ):

```sql
SELECT length('Coffee'), length('กาแฟ'), length(''), length(NULL);
```

`substr` cuts out a piece. Without a length, it goes to the end; a negative start counts from the end:

```sql
SELECT name, substr(name, 1, 3), substr(name, -3), substr(name, 4) FROM product WHERE category_id = 2;
```

`replace` takes the dashes out of phone numbers, and `trim` removes the spaces people type by mistake (the brackets show where the text begins and ends):

```sql
SELECT name, phone, replace(phone, '-', '') AS digits FROM customer WHERE phone IS NOT NULL;
```

```sql
SELECT '[' || trim('  Coffee  ') || ']', '[' || ltrim('  Coffee  ') || ']', '[' || rtrim('  Coffee  ') || ']';
```

Functions can be put inside one another. `instr(name, ' ')` finds the space between first name and surname; `substr` up to just before it gives the first name:

```sql
SELECT name, instr(name, ' ') AS space_at, substr(name, 1, instr(name, ' ') - 1) AS first_name FROM customer;
```

## Types: typeof() and CAST

Every value has a **type**. `typeof()` says which: `integer` (whole number), `real` (number with a fraction), `text`, `blob` (raw bytes) or `null`. In the shop, `price` is `real` and `stock` is `integer`:

```sql
SELECT typeof(1), typeof(1.0), typeof('1'), typeof(NULL), typeof(price), typeof(stock) FROM product WHERE id = 1;
```

`CAST(value AS type)` turns a value into another type. Text to a number, a fraction to a whole number (the fraction is dropped, not rounded), a whole number to `REAL` to avoid whole-number division:

```sql
SELECT CAST('42' AS INTEGER) + 1, CAST(55.9 AS INTEGER), CAST(7 AS REAL) / 2, CAST(42 AS TEXT), CAST('12abc' AS INTEGER), CAST('abc' AS INTEGER);
```

Turning text into a number reads the digits at the start and stops at the first character that isn't one: `'12abc'` gives `12`, and `'abc'` gives `0`, with no error. Arithmetic does the same by itself; `||` turns numbers into text:

```sql
SELECT '3' + 4, '3' || 4, '3 apples' + 4;
```

> [!TIP]
> Because a bad number quietly becomes `0` instead of an error, check data that comes from outside (a file, a form) before calculating with it. `typeof()` shows what is really in a column.

## Numbers for people: round, abs, printf

`round(x, n)` rounds to `n` decimal places (without `n`, to a whole number, but still a `real`). Halves go away from zero: `2.5` becomes `3`, `-2.5` becomes `-3`. `abs(x)` drops the minus sign:

```sql
SELECT round(55 * 1.07, 2), round(58.85), round(2.5), round(-2.5), round(1234.5678, 1), abs(-15), abs(15);
```

Prices with 7% VAT, rounded to satang (2 places):

```sql
SELECT name, price, round(price * 1.07, 2) AS with_vat FROM product;
```

`round` gives a number, so `42.8` still shows one decimal place. To *show* a number in a fixed form, use `printf()` (`format()` is the same function under another name). It takes a template text, with a `%` sign for each value:

| In the template | Shows |
|---|---|
| `%d` | a whole number |
| `%.2f` | a number with 2 decimal places |
| `%s` | text |
| `%,d` | a whole number with commas every 3 digits |
| `%5d`, `%-8s` | padded to 5 (8) characters, on the right (left) |
| `%%` | a real `%` |

```sql
SELECT printf('%.2f', 55), printf('%d items', 12), printf('%5d|', 42), printf('%-8s|', 'Pen'), printf('%,d', 1234567), printf('%.1f%%', 12.345);
```

```sql
SELECT name, printf('%8.2f', price) AS price, format('%s: %d left', name, stock) AS note FROM product WHERE category_id = 3;
```

`printf` gives **text**. Use it for the last step, showing; keep calculating and sorting with the numbers themselves (sorted as text, `'150.00'` would come before `'25.00'`).

> [!TRY]
> 1. Show each order line's `order_id`, `product_id` and what the line costs, named `total`.
> 2. Show each customer's name in capitals, and how many characters it has.
> 3. Show each product's price and its price with 7% VAT, rounded to 2 decimal places.
> 4. Show a label for each product like `Coffee: 55.00 baht`.

```sql answer
SELECT order_id, product_id, qty * price AS total FROM order_item;
SELECT upper(name) AS name, length(name) AS letters FROM customer;
SELECT name, price, round(price * 1.07, 2) AS with_vat FROM product;
SELECT printf('%s: %.2f baht', name, price) AS label FROM product;
```
