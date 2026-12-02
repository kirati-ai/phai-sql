# What a database and SQL are

:: Before the first statement: databases, tables, and the practice shop used all through this guide.

## What a database is

Think of a small shop. It has to remember what it sells, at what price, how many are left, who its customers are, and who ordered what and when. In a notebook or a spreadsheet that soon gets hard to search, easy to get wrong, and impossible for several people to change at once.

A **database** keeps data in order, so that programs can find, add, change and delete it quickly and correctly, even when there are millions of rows.

The most common databases keep their data in **tables**, like sheets in a spreadsheet:

- A **table** holds one kind of thing: products, customers.
- A **column** is one piece of information: a name, a price, how many are in stock.
- A **row** is one item: one product, one customer.

## What SQL is

**SQL** (say "S-Q-L" or "sequel") is the language for talking to a database. You tell the database *what* you want, and it works out how to find it.

SQL reads almost like English: "select the name and the price from the products":

```sql
SELECT name, price FROM product;
```

SQL is a standard that has been in use for more than 50 years. Learn it once and it works with almost every database, and it will be with us for a long time yet.

> [!NOTE]
> The statements in this guide are written in SQLite's SQL, which is what **phai-sql**, Phai's own database, speaks. Most of it is the same in other databases; where they differ, the chapter says so.

## The practice shop

Every chapter uses the data of one small shop. It has five tables:

| Table | What it holds | Columns |
|---|---|---|
| `category` | kinds of product | `id`, `name` |
| `product` | the products | `id`, `name`, `category_id`, `price`, `stock` |
| `customer` | the customers | `id`, `name`, `city`, `phone`, `joined` (the day they joined) |
| `orders` | orders | `id`, `customer_id`, `ordered` (the day), `status` |
| `order_item` | what is in each order | `order_id`, `product_id`, `qty`, `price` (the price it sold at) |

Here is the whole category table:

```sql
SELECT * FROM category;
```

The table under a statement is **the real result**. When this page was made, every statement in it was run on phai-sql and checked against SQLite to give the same answer. Run it yourself and you will see exactly the same.

`product` has a `category_id` that says which category a product is in: `Coffee` has `category_id` 1, the `Drinks` category. Linking tables by their `id` numbers like this is the heart of a database; the JOIN chapters use it a lot.

```sql
SELECT * FROM product;
```

## Where to run the statements

- **Phai Database Studio**: open *Help > SQL Lessons* (or press <kbd>F1</kbd>). It has this same practice shop, ready to type into and run, with a button that checks your answer.
- **phai-sql in a Rust program**: `Database::query` and `Database::execute` (see phai-sql's README).
- **Any other program that opens SQLite files**: a phai-sql file is a SQLite file, byte for byte.

The whole shop is in [practice.sql](../src/practice.sql): run it in an empty database and you have the shop of this guide.

## How to read this guide

- Read the chapters in order; each builds on the ones before. Skip what you already know.
- **Type every statement yourself** instead of copying it: your hands learn faster than your eyes.
- Change the examples and see what changes in the result. Mistakes are fine: the error message tells you where.
- Each chapter ends with exercises, **Try it**. Do them yourself first, then open the answer.

> [!TRY]
> Run `SELECT * FROM customer;` to see how many customers the shop has and where they live, then look at the `orders` table to see which statuses an order can have.

```sql answer
SELECT * FROM customer;
SELECT * FROM orders;
```
