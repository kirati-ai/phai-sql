# Learn SQL with Phai

:: SQL from the first step to the advanced, one step at a time, on one small shop's data all the way through. A gift of knowledge: free to use, free to learn, free to pass on.

## Where to start

[[01-welcome.html|Getting started|What a database is, SELECT, WHERE, sorting, calculations and dates]]
[[09-aggregates.html|Summing up and combining|Counting, totals, averages, groups, JOINs of several tables, subqueries and CASE]]
[[16-insert.html|Changing data|Adding, changing, deleting, UPSERT, RETURNING and transactions]]
[[20-create-table.html|Designing a database|Making tables, rules for the data, foreign keys, good design and indexes]]
[[26-with.html|Advanced|WITH, queries that call themselves, window functions, views, triggers, JSON and Thai text]]
[[34-performance.html|In real work|Making queries fast, keeping SQL injection out, and every statement on one page]]

## If you have never written SQL

That's fine: this guide is written for people starting from zero. A way through it:

1. Read [chapter 1](01-welcome.html) to meet the practice shop; every chapter uses it.
2. Go in order. Type each example yourself, then change it and see what changes.
3. Do every **Try it** at the end of a chapter: yourself first, then the answer.
4. The first two parts are what you will use every day: learn them well. The rest can come later.

> [!NOTE]
> Every example in this guide was run when the page was made, on **phai-sql**, Phai's own database, and checked against SQLite to give the same answer. The results you see are real: if yours differ, something was typed differently.

## Learn alongside the program

In **Phai Database Studio**, open *Help > SQL Lessons* (<kbd>F1</kbd>): it has the same shop as this guide, ready to type SQL into and run, a button that checks your answer, and one that makes the data again when you have deleted it all.
