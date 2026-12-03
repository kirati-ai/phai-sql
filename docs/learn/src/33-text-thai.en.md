# Text and Thai

:: How SQL counts, searches, compares and sorts text, and what to watch for when the text is Thai.

## length() counts characters, not what you see

`length(x)` of a text counts its **characters**. In Thai that is not always what the eye counts as letters: vowels above and below a consonant, tone marks and `ำ` are characters of their own:

```sql
SELECT length('Coffee') AS coffee, length('กาแฟ') AS kafae, length('น้ำ') AS nam, length('สวัสดี') AS sawasdee;
```

`กาแฟ` is 4 characters, as it looks. But `น้ำ` is 3 (น, the tone mark ้, and ำ) and `สวัสดี` is 6 (ส ว ั ส ด ี), although it takes four places on the line.

Stored in the file, text is UTF-8, and each Thai character takes 3 bytes. `octet_length(x)` (or `length` of the text turned into a BLOB) counts bytes:

```sql
SELECT length(CAST('Coffee' AS BLOB)) AS coffee_bytes, length(CAST('กาแฟ' AS BLOB)) AS kafae_bytes, octet_length('กาแฟ') AS octets;
```

> [!TIP]
> When a program limits a name to "50 letters", decide whether it means characters (`length`) or bytes (`octet_length`). A Thai name of 20 characters is 60 bytes; a column or a screen sized for 50 bytes will cut it off in the middle.

## upper() and lower() leave Thai alone

`upper` and `lower` change the capitals of the English letters A to Z. Thai has no capitals, so Thai letters pass through untouched:

```sql
SELECT upper('Green Tea ชาเขียว') AS up, lower('BANGKOK กรุงเทพฯ') AS low;
```

## Thai words in a table of our own

The practice shop's names are in English. To try Thai, make a table of the products' Thai names, linked to `product` by `product_id`:

```sql
CREATE TABLE product_th (
  product_id INTEGER PRIMARY KEY REFERENCES product(id),
  name       TEXT NOT NULL
);

INSERT INTO product_th (name, product_id) VALUES
  ('กาแฟ', 1), ('ชาเขียว', 2), ('น้ำส้ม', 3), ('ครัวซองต์', 4),
  ('ขนมปังกล้วย', 5), ('ชีสเค้ก', 6), ('มันฝรั่งทอด', 7), ('มะม่วงอบแห้ง', 8),
  ('เม็ดมะม่วงหิมพานต์', 9), ('สมุด', 10), ('ปากกา', 11), ('ปากกาเน้นข้อความ', 12);

SELECT * FROM product_th;
```

## Searching Thai: LIKE, instr, substr, trim

`LIKE` (chapter 5) works with Thai as with English: `%` is any run of characters, `_` one character. Everything with มะม่วง (mango) in its name:

```sql
SELECT product_id, name FROM product_th WHERE name LIKE '%มะม่วง%' ORDER BY product_id;
```

Dried mango, and cashew nuts too, whose Thai name `เม็ดมะม่วงหิมพานต์` has มะม่วง inside it. A search for words that *start* with ปากกา (pen) finds the pen and the highlighter:

```sql
SELECT product_id, name FROM product_th WHERE name LIKE 'ปากกา%' ORDER BY product_id;
```

`instr(text, part)` gives the place where `part` starts (counting characters from 1), or 0 when it isn't there. `substr(text, start, n)` cuts out `n` characters:

```sql
SELECT name, instr(name, 'ม่วง') AS at, substr(name, 1, 3) AS first_3
FROM product_th
WHERE instr(name, 'ม่วง') > 0;
```

Look at `first_3` of the second row: `เม็` is three characters (เ, ม, the mark ็), not three letters you would read. Cutting Thai by characters can leave a mark without its letter, or a word cut in half.

> [!WARN]
> A Thai search must match every mark. Someone who types มะมวง, forgetting the tone mark, finds nothing at all:

```sql
SELECT (SELECT count(*) FROM product_th WHERE name LIKE '%มะม่วง%') AS with_mark,
       (SELECT count(*) FROM product_th WHERE name LIKE '%มะมวง%') AS without_mark;
```

`trim` takes spaces off both ends, `ltrim` only the left (the start), `rtrim` only the right. Give it a second argument and it takes off those characters instead of spaces. The `[ ]` show where the text begins and ends:

```sql
SELECT '[' || trim('  ชาเขียว  ') || ']', '[' || ltrim('  ชาเขียว  ') || ']', '[' || rtrim('  ชาเขียว  ') || ']', trim('--ชาเขียว--', '-');
```

## COLLATE NOCASE: comparing without capitals

Normally `=` compares text exactly, capitals included. `COLLATE NOCASE` after a comparison makes it ignore the difference between capitals and small letters:

```sql
SELECT 'Bangkok' = 'BANGKOK', 'Bangkok' = 'BANGKOK' COLLATE NOCASE;
```

Useful when people type a city in all sorts of ways:

```sql
SELECT name, city FROM customer WHERE city = 'bangkok' COLLATE NOCASE ORDER BY id;
```

`NOCASE` knows only the English letters A to Z. Letters such as É and é are still different to it; and Thai has no capitals, so `NOCASE` changes nothing for Thai:

```sql
SELECT 'élan' = 'ÉLAN' COLLATE NOCASE AS accented, 'elan' = 'ELAN' COLLATE NOCASE AS plain;
```

## Sorting Thai: code order and dictionary order

`ORDER BY` on text sorts by each character's number in Unicode (its **code point**), one character at a time. For English that is alphabetical order. For Thai it is *nearly* right, with one big exception:

```sql
SELECT name FROM product_th ORDER BY name;
```

`เม็ดมะม่วงหิมพานต์` comes last, after สมุด. The vowels written *before* a consonant, เ แ โ ใ ไ, have bigger numbers than every consonant, so every word starting with them goes to the end. A Thai dictionary sorts by the consonant first: เม็ด belongs with the ม words. A short list shows it plainly:

```sql
SELECT column1 AS word FROM (VALUES ('ไก่'), ('กา'), ('เกาะ'), ('ขนม'), ('แกง'), ('โต๊ะ'), ('ข้าว'), ('ใจ'), ('จาน'), ('ก้าว'))
ORDER BY word;
```

เกาะ, แกง, โต๊ะ, ใจ and ไก่ are all at the bottom, after จาน.

**Phai SQL** has a collation of its own for this, `COLLATE THAI`: Thai **dictionary order**. A leading vowel is sorted after the consonant it is written before (as it is said), and tone marks only decide between words that are otherwise the same (กา before ก่า before ก้า):

```sql phai
SELECT column1 AS word FROM (VALUES ('ไก่'), ('กา'), ('เกาะ'), ('ขนม'), ('แกง'), ('โต๊ะ'), ('ข้าว'), ('ใจ'), ('จาน'), ('ก้าว'))
ORDER BY word COLLATE THAI;
```

Now the ก words are together (กา, ก้าว, เกาะ, แกง, ไก่), then the ข words, จ, and โต๊ะ last, under ต. The product names in dictionary order:

```sql phai
SELECT name FROM product_th ORDER BY name COLLATE THAI;
```

`เม็ดมะม่วงหิมพานต์` is now among the ม words, after มันฝรั่งทอด and before สมุด.

> [!NOTE]
> `COLLATE THAI` is Phai SQL's own; SQLite hasn't got it. The same query in SQLite stops with the error "no such collation sequence: THAI". The blocks marked Phai SQL in this chapter run on Phai SQL only.

Because a Phai SQL file must stay a SQLite file that SQLite can read and check, `COLLATE THAI` is for queries only (`ORDER BY`, `WHERE`, `GROUP BY`), never part of a table or an index. Phai SQL refuses it there, with a clear message:

```sql phai error
CREATE TABLE word (w TEXT COLLATE THAI);
```

## Thai names: keep them tidy before you search

Searching people's names goes wrong far more often because of how the names were typed than because of SQL. Here are the customers' names in Thai, in a table of their own; two of them were typed carelessly, as happens in real data: Malee's has two spaces in the middle, Anan's a space at the start:

```sql
CREATE TABLE customer_th (
  id   INTEGER PRIMARY KEY REFERENCES customer(id),
  name TEXT NOT NULL,
  city TEXT
);

INSERT INTO customer_th (name, city, id) VALUES
  ('สมชาย ใจดี', 'กรุงเทพฯ', 1), ('มาลี  ศรีสุข', 'เชียงใหม่', 2), (' อนันต์ วงศา', 'กรุงเทพฯ', 3),
  ('พิม ไชยา', 'ภูเก็ต', 4), ('นรินทร์ ทองดี', 'ขอนแก่น', 5), ('กันยา บุญมี', 'เชียงใหม่', 6),
  ('วิชัย แซ่ลิ้ม', 'กรุงเทพฯ', 7), ('ศิริพร แก้วดี', 'ภูเก็ต', 8), ('ตะวัน รุ่งเรือง', 'ขอนแก่น', 9),
  ('ลลิตา มีสุข', 'กรุงเทพฯ', 10);
```

Look for the two of them by name, typed properly:

```sql
SELECT id, name FROM customer_th WHERE name = 'มาลี ศรีสุข' OR name = 'อนันต์ วงศา' ORDER BY id;
```

Nothing. The spaces are invisible on screen, but `[ ]` and `length` show them:

```sql
SELECT id, '[' || name || ']' AS name, length(name) FROM customer_th WHERE id IN (2, 3);
```

The cure is to tidy the data once, and to tidy everything that goes in from then on the same way: `trim` the ends, and turn double spaces into one. The `WHERE` changes only the rows that need it:

```sql
UPDATE customer_th SET name = trim(replace(name, '  ', ' '))
WHERE name <> trim(replace(name, '  ', ' '));
SELECT id, name FROM customer_th WHERE name = 'มาลี ศรีสุข' OR name = 'อนันต์ วงศา' ORDER BY id;
```

2 rows tidied, and both are found now. (One `replace` turns each pair of spaces into one; three spaces in a row would need it again.)

Thai has a trap of its own as well: some marks can be typed in two ways that look exactly the same. `ำ` (sara am) is one character, but some people type the circle `ํ` and `า` instead, two characters. To SQL they are different texts:

```sql
SELECT 'น้ำ' = 'น้ํา' AS same, length('น้ำ') AS len_1, length('น้ํา') AS len_2,
       replace('น้ํา', 'ํา', 'ำ') = 'น้ำ' AS same_after;
```

They look alike but are not equal; one is 3 characters, the other 4. After `replace` turns `ํา` into `ำ`, they match.

> [!TIP]
> Search tips for Thai: keep spaces one way everywhere (one space between first name and surname, none at the ends); turn look-alike forms into one form (`ํา` into `ำ`) **when the data goes in**, not at every search; search with `LIKE '%...%'` when people may type only part of a name; and sort with `COLLATE THAI` when Thai people will read the list.

With the names tidied, here are the customers by city and then by name, both in dictionary order. In plain code order เชียงใหม่ would come last, after ภูเก็ต; in dictionary order it sits under ช:

```sql phai
SELECT name, city FROM customer_th ORDER BY city COLLATE THAI, name COLLATE THAI;
```

> [!TRY]
> 1. Show the Thai names of the products that have กา in them, with their length in characters.
> 2. From `customer`, show the customers whose city is `BANGKOK`, ignoring capitals, sorted by name.
> 3. (Phai SQL) Show the Thai names of all customers in Thai dictionary order.

```sql answer
SELECT name, length(name) FROM product_th WHERE name LIKE '%กา%' ORDER BY product_id;

SELECT name, city FROM customer WHERE city = 'BANGKOK' COLLATE NOCASE ORDER BY name;
```

```sql phai answer
SELECT name FROM customer_th ORDER BY name COLLATE THAI;
```
