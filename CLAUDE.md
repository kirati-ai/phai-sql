# phai-sql: read this first

phai-sql is a database engine in Rust that reads and writes SQLite files, compatible both ways,
and encrypts them as SQLCipher 4 does. It doesn't wrap SQLite's code. SQLite (through
`rusqlite`, bundled 3.54.1) is only the referee in the tests. The owner writes in Thai; answer
in Thai.

## Think ahead: "what if..." (every Phai repository, same as D:\Project.Rust\CLAUDE.md)

- **Think ahead: "what if..."** (the owner, 2026-12-06: "เราจะรอให้เกิดขึ้นก่อนไม่ได้ เราจะต้องสมมติฐานก่อนว่า ถ้า...").
  And 2026-12-06: "ต้องสมมติฐาน เหตุการณ์ที่จะเกิดขึ้น มีได้กี่ทาง รับได้มากน้อยแค่ไหน และเขียน code ออกมารองรับ".
  Before writing, list every way it can go (a script or a late stylesheet changes it, it is removed,
  nested, zoomed, off screen, right-to-left, in an iframe, under fast or odd input) and how much it
  must bear (thousands of items, huge pages, long sessions that only add, fast repeats): no work that
  grows as the square of the count, nothing that keeps growing without being cleared. Write the code
  for each, in the same change, and test those that can be tested. A gap nobody has seen yet is
  still a gap: never leave a known one as "rare".

## Before any work

1. Read **HANDOFF.md's last section**, "2026-11-29, night, end of the day: where the whole
   project stands" (or a newer end-of-day section, if there is one). It says where each stage is
   and what comes next, in order. Every stage of the blueprint is done; UPDATE's speed has its
   own notes in docs/update-speed.md.
2. Read **docs/positioning.md**: what phai-sql competes on, who would use it, and the owner's
   questions still open. Their answers may change the order of the work.
3. **docs/blueprint.md** is the plan, with its stages. **docs/facts.md** holds the measured facts
   and numbers for the website (phai-sql.monrak.net). Keep it true: every number with its
   source and its limits.

When the owner says "ทำต่อ" ("carry on"), take the next item of HANDOFF's "Next, in this order"
and work through it without asking at each step. Write a HANDOFF section for each finished
item, and commit.

## Rules (the owner's; they always hold)

- **Commit locally. Push only when the owner says so.**
- **Ask before downloading** anything from outside (crates, toolchains, test corpora).
- **Never read MySQL or MariaDB code** (GPL). SQLite's source is public domain and may be read.
- **Cryptography from RustCrypto only.**
- **Every file phai-sql writes must pass SQLite's `PRAGMA integrity_check`.**
- **After changing `src/file/wal.rs`, `src/file/pager.rs` or the B-tree writer
  (`src/file/write.rs`, `src/file/autovac.rs`):** run the 10-minute soak (below) before
  committing.
- **What phai-sql can't do exactly as SQLite does, it refuses with a clear error**
  (`Error::Unsupported`). It never does it differently without a word.
- **Behaviour matches SQLite 3.54.1:** results, error messages, the file. A test runs the same
  statements on both (`tests/common/mod.rs`, `Pair`).
- **Stage 5 (the MySQL server) was started on 2026-11-28 at the owner's word** (`src/server/`,
  `src/bin/phai-sql-server.rs`). Its SQL follows docs/dialect.md, whose rows are still proposals
  for the owner to confirm.
- **Claims are never made without evidence.** When a number looks too good (as the "3 times
  faster writes" did), find out why before writing it down.

## Building and testing

- `cargo test --offline --release`: the whole suite, about 10 minutes. Run it in the background.
- **sqllogictest** (all 622 files pass; keep it so). **Run it only when the owner asks** (the
  owner's word, 2026-11-30); when a change touches what decides a query's result (parser, exec,
  dml, func, convert, schema), say it wasn't run:
  `cargo run --release --example slt -- D:\Project.Rust\sqllogictest-dl\src\sqllogictest-master\test`
  The corpus is outside the repo.
- **The soak:** copy `target/release/examples/soak.exe` (from `cargo build --release --example soak`)
  to a scratch folder, then run `SOAK_DIR=<folder> ./soak.exe 10` there.
- **Fuzzing** (nightly toolchain; the MSVC ASan DLL on PATH):
  `cargo +nightly fuzz run --release file fuzz/corpus-run/file fuzz/corpus/file -- -max_total_time=600 -timeout=10 -rss_limit_mb=2048`.
  HANDOFF's "cargo-fuzz, and what it found" has the PATH and how to make the seed corpus.
- **The server against real MySQL clients:** `tests/server.rs` runs `D:\DesktopServer`'s MySQL 8.0
  `mysql` / `mysqldump` and PHP 8.2 (mysqli, PDO); skipped with a note when they aren't there.
- **One query asked of both SQLite and phai-sql:**
  `cargo run --release --example ask -- "<setup sql>" "<query>"`
- **The SQL guide** (docs/learn, "เรียน SQL กับ Phai", Thai and English):
  `cargo run --release --example learn` builds it from docs/learn/src; every example runs on
  phai-sql and SQLite and the build fails when they disagree. How to write a chapter:
  docs/learn/src/WRITING.md.
- **Benchmarks:** `examples/bench_db.rs` (reads) and `examples/bench_write.rs` (writes; use
  `--only sqlite|ours` so each side's peak memory is its own). docs/facts.md has the commands.

- **Phai Database Studio** is its own repository since 2026-12-01:
  `D:\Project.Rust\phai-database-studio` (its CLAUDE.md, HANDOFF.md and ENGINE-NEEDS.md, what it
  wants from this engine). It builds on this folder by path, so a change to the engine's public
  API shows there; `cargo test` there checks it still builds and runs.

## Editing tips that saved time

- Some source files use CRLF line endings, and `src/sql/func.rs` holds NUL characters. For
  edits spanning several lines, a small Python script that normalises the line endings, replaces
  and restores them is safer than shell quoting.
- Write a HANDOFF section in the style of the ones before it: what was done, as SQLite does it,
  what is not done yet, and the tests.
