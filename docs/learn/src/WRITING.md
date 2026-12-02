# Writing a chapter of "เรียน SQL กับ Phai" (Learn SQL with Phai)

The guide is a gift (วิทยาทาน): SQL taught from zero to advanced, in Thai and English, on one
practice shop. Pages are built by `examples/learn.rs` into `docs/learn/th/` and `docs/learn/en/`.
The look is Phai Studio's help (phai-studio/docs/help); don't restyle it.

## Files

- `toc.txt`: the order of the chapters and parts.
- `NN-name.th.md` and `NN-name.en.md`: one chapter, Thai and English. **Both say the same thing
  and have the same SQL blocks in the same order** (the Thai may use Thai text values in
  examples where it reads better; then the English uses the same values).
- `practice.sql`: the shop (the same as Phai Database Studio's Help > SQL Lessons). Every
  chapter starts from a fresh copy of it, foreign keys on; the blocks of a chapter run in order,
  so a chapter's changes carry on to its later blocks.
- Read `01-welcome.*.md` and `02-select.*.md` first: they are the model for tone and layout.

## Check and see

- `./target/release/examples/learn.exe 05` checks every chapter whose name starts with `05`:
  each statement runs on phai-sql and on SQLite; the run fails if they disagree, if a block
  marked `error` doesn't fail, or a block not so marked does. **A chapter is done only when its
  check passes.**
- `PHAI_LEARN_SHOW=1 ./target/release/examples/learn.exe 05` also prints every statement with
  what it really gave. **The words around an example must match its real result** (counts,
  values, order): look before you write "this gives 3 rows".
- `PHAI_LEARN_DRAFT=1 ./target/release/examples/learn.exe` writes the whole site (chapters not
  written yet get a placeholder).

## Markdown the builder understands

- `# Title` (first line; no number: the builder numbers chapters), then `:: one line` (the lead,
  grey under the title).
- `## Heading`, `### Heading`, paragraphs, `- ` and `1. ` lists, `| a | b |` tables (a `|---|`
  line after the header), inline `code`, **bold**, *italic*, [link](url), `<kbd>F1</kbd>`.
- Boxes: a block of `> ` lines starting with `> [!NOTE]` or `> [!TIP]` (green note), `> [!WARN]`
  (yellow warning), `> [!TRY]` (the exercise box, "ลองทำ" / "Try it").
- Fenced blocks: ```` ```sql ```` runs and shows its result. After `sql`:
  - `norun`: shown, not run (for what phai-sql can't run; say so in the text).
  - `hide`: run, not shown (setup a later block needs).
  - `error`: its last statement must fail on both engines (those before it must not); the error
    message is shown.
  - `answer`: an exercise's answer, folded under "ดูเฉลย / Show the answer", run on a copy so it
    changes nothing after it. Put it right after the `> [!TRY]` box.
  - `phai`: run on phai-sql only (SQLite hasn't got it, e.g. `COLLATE THAI`); badge "phai-sql".
  - `all`: show every row (else the first 20).
  - Several statements in one block run in order; each result with rows is shown, else the
    last statement's outcome ("3 rows changed").
- Any other fence (```` ```text ````) is shown as plain text.

## How to write

- **Thai first, for people who start from zero.** Plain, warm, short sentences, as Phai Studio's
  help writes ("ไม่เป็นไรครับ"). Explain *why* before *how*. One idea at a time, each with an
  example that runs, then a sentence on what the result shows.
- Thai terms: give the English word once in brackets the first time (คอลัมน์ (column)), then
  use the one people use. SQL words stay in English (`SELECT`, `JOIN`).
- English: the same content, natural plain English, not a word-for-word translation.
- Every chapter: a lead line; 3 to 7 `##` sections; examples on the shop's data; at least one
  `> [!WARN]` or `> [!TIP]` where beginners really trip; ends with a `> [!TRY]` box of 2 to 4
  numbered exercises and one `sql answer` block answering all of them.
- Detailed, not padded: a beginner should be able to learn the topic from the chapter alone.
- Never claim what you haven't run. What phai-sql can't do, say plainly (and use `norun`).

## What phai-sql doesn't do (2026-12-02)

- `EXPLAIN QUERY PLAN` / `EXPLAIN` (a syntax error): show plans as `norun` text, and say Phai
  Database Studio shows a query's plan (*Display Plan*).
- `timediff()`, `generate_series`, `median()`: not there (SQLite has no generate_series or
  median either).
- An alias or `INDEXED BY` on the table of UPDATE / DELETE (`UPDATE product AS p`): refused.
- A WITH name that is the name of the table an UPDATE or DELETE changes: refused.
- `ATTACH`, virtual tables (FTS5, R-Tree): not there. `ANALYZE` is (sqlite_stat1 and
  sqlite_stat4 as SQLite writes them); `PRAGMA optimize` refuses when its choice would hang on
  SQLite's query planner having used the statistics.
- `COLLATE THAI` (Thai dictionary order) is phai-sql's own: `sql phai` blocks.
- What it does: everything else of SQLite 3.54's SQL that a guide like this needs: joins of
  every kind, subqueries, CTEs (also WITH ... INSERT / UPDATE / DELETE), window functions,
  UPSERT, RETURNING, triggers, views, an aggregate's own ORDER BY and FILTER, generated columns, STRICT tables, JSON (json_extract,
  `->`, `->>`, json_each, json_group_array, json_object), date functions, printf/format.
