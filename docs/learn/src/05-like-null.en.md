# LIKE and NULL

:: Searching text by a pattern, and the value that isn't there: NULL, and why it behaves so strangely.

## LIKE: text that matches a pattern

`=` wants the whole text to match exactly. Often you know only part of it: names that start with C, names with "Tea" in them. `LIKE` compares text with a **pattern** (a template) in which two characters are special:

| In the pattern | Matches |
|---|---|
| `%` | any run of characters, of any length, even none |
| `_` | exactly one character, whatever it is |

Products whose names start with C:

```sql
SELECT name FROM product WHERE name LIKE 'C%';
```

Names with "Tea" anywhere in them (a `%` on each side):

```sql
SELECT name FROM product WHERE name LIKE '%Tea%';
```

Names that end in s:

```sql
SELECT name FROM product WHERE name LIKE '%s';
```

`_` counts characters. Three `_` mean "exactly three characters", and only `Pen` fits:

```sql
SELECT name FROM product WHERE name LIKE '___';
```

The two can be mixed. Phone numbers that start with `08`, then any one digit, then `-1`, then anything:

```sql
SELECT name, phone FROM customer WHERE phone LIKE '08_-1%';
```

## LIKE and capital letters

Unlike `=`, `LIKE` doesn't care about capitals, so `'c%'` finds the same 4 products as `'C%'`:

```sql
SELECT name FROM product WHERE name LIKE 'c%';
```

But only for the 26 letters of English (A to Z). Letters such as `Ä` and `ä` count as different. Thai has no capitals, so a Thai pattern simply matches the same characters:

```sql
SELECT 'กาแฟเย็น' LIKE '%กาแฟ%', 'Ä' LIKE 'ä', 'Coffee' LIKE 'coffee';
```

To search for a real `%` or `_`, choose an **escape** character with `ESCAPE`: the character after it is taken as it is. `'%\%' ESCAPE '\'` means "anything, ending in a real %":

```sql
SELECT '50%' LIKE '%\%' ESCAPE '\', '500' LIKE '%\%' ESCAPE '\';
```

> [!TIP]
> A pattern with no `%` or `_` in it is like `=` that ignores capitals: `city LIKE 'bangkok'` finds the 4 customers in `Bangkok`, which `city = 'bangkok'` in chapter 3 couldn't.

## GLOB: patterns, capitals counted

`GLOB` is SQLite's other way of matching a pattern. It uses the signs of file names on a computer: `*` for any run of characters, `?` for one character. And it **does** care about capitals:

```sql
SELECT name FROM product WHERE name GLOB 'C*';
```

```sql
SELECT name FROM product WHERE name GLOB 'c*';
```

The first finds 4 products, the second none. `GLOB` also takes a set of characters in square brackets. `[A-D]*` is "starts with A, B, C or D":

```sql
SELECT name FROM product WHERE name GLOB '[A-D]*';
```

`GLOB` is SQLite's own; most other databases haven't got it. `LIKE` is everywhere.

## NULL: no value

Two customers have no phone number in the shop's data. Their `phone` is `NULL`: not zero, not empty text, but "there is no value here", "we don't know". Let's look for them with `=`:

```sql
SELECT name, phone FROM customer WHERE phone = NULL;
```

Nothing. **`= NULL` never matches anything.** Think of `NULL` as "unknown": is an unknown phone number equal to an unknown? We can't say. The answer to that question isn't "yes" but "unknown" too, and `WHERE` keeps only the rows whose answer is yes.

To ask about `NULL`, use `IS NULL` and `IS NOT NULL`:

```sql
SELECT name, phone FROM customer WHERE phone IS NULL;
```

```sql
SELECT name, phone FROM customer WHERE phone IS NOT NULL;
```

2 customers without a phone, 8 with. Comparing anything with `NULL` by `=` or `<>` gives `NULL`; only `IS` gives a real yes or no. And empty text `''` and zero are values, not `NULL`:

```sql
SELECT NULL = NULL, NULL <> 1, 1 = 1, NULL IS NULL, '' IS NULL, 0 IS NULL;
```

`NULL` slips through "not equal" too. Customers whose phone is not `081-234-5678`: you might expect 9, but the 2 without a phone aren't there, because `NULL <> '081-234-5678'` is unknown, not yes:

```sql
SELECT name, phone FROM customer WHERE phone <> '081-234-5678';
```

7 rows. To include them, say so: `phone <> '081-234-5678' OR phone IS NULL`, or use `IS NOT`, which treats `NULL` as a value like any other:

```sql
SELECT name, phone FROM customer WHERE phone IS NOT '081-234-5678';
```

9 rows.

> [!WARN]
> Never write `= NULL` or `<> NULL`: they match nothing. Use `IS NULL` and `IS NOT NULL`. And when a column may hold `NULL`, ask yourself what a condition like `<>` does with those rows.

## Three answers: yes, no, unknown

With `NULL` around, a condition has three possible answers: true (`1`), false (`0`) and unknown (`NULL`). This is called **three-valued logic**. `AND`, `OR` and `NOT` follow common sense, if you read `NULL` as "might be either":

```sql
SELECT NULL AND 0, NULL AND 1, NULL OR 1, NULL OR 0, NOT NULL;
```

- `NULL AND 0` is `0`: one side is already false, so `AND` is false whatever the unknown is.
- `NULL AND 1` is `NULL`: it depends on the unknown.
- `NULL OR 1` is `1`: one side is already true.
- `NULL OR 0` is `NULL`, and `NOT NULL` (the opposite of unknown) is still unknown.

Arithmetic and joining text with `NULL` give `NULL` too: an unknown plus 5 is still unknown, even an unknown times zero:

```sql
SELECT NULL + 5, NULL * 0, 'Tel: ' || NULL, 5 > NULL;
```

This is the trap of `NOT IN` promised in chapter 4. `2 NOT IN (1, NULL)` asks "is 2 neither 1 nor the unknown?" and the database can't say, so the answer is `NULL`, and a `WHERE` with it keeps no row at all:

```sql
SELECT 1 IN (1, NULL), 2 IN (1, NULL), 2 NOT IN (1, NULL), 2 NOT IN (1, 3);
```

## coalesce() and ifnull(): a value instead of NULL

When showing data, it's often nicer to show something in place of `NULL`. `coalesce()` takes several values and gives back the first one that isn't `NULL`:

```sql
SELECT name, coalesce(phone, 'no phone') AS phone FROM customer;
```

```sql
SELECT coalesce(NULL, NULL, 'third', 'fourth');
```

`ifnull(a, b)` is the same thing for exactly two values. (`AS phone` names the result's column; chapter 7 tells more.)

```sql
SELECT name, ifnull(phone, '-') AS phone FROM customer;
```

> [!TRY]
> 1. Show the customers whose names contain `dee`.
> 2. Show the products whose names are exactly 6 characters long.
> 3. Show the customers who have no phone number, with their city.
> 4. Show every customer's name and phone, with `-` where there is no phone.

```sql answer
SELECT name FROM customer WHERE name LIKE '%dee%';
SELECT name FROM product WHERE name LIKE '______';
SELECT name, city FROM customer WHERE phone IS NULL;
SELECT name, ifnull(phone, '-') AS phone FROM customer;
```
