# phai-sql: a guide for AI agents and contributors

This file is for any AI agent (any assistant, not only one) and any person who works in this
repository. Read it first, then HANDOFF.md's last section and docs/positioning.md.

phai-sql is part of the Phai family, made by Monrak Net. It is a database engine in Rust that reads
and writes SQLite files, compatible both ways, and encrypts them as SQLCipher 4 does. It doesn't
wrap SQLite's code: SQLite (through `rusqlite`, bundled 3.54.1) is only the referee in the tests.
It also speaks the MySQL protocol (stage 5, the server). Thai is the project's first language;
English is welcome.

## Before any work

1. Read **HANDOFF.md's last section**, "2026-11-29, night, end of the day: where the whole
   project stands" (or a newer end-of-day section, if there is one). It says where each stage is
   and what comes next, in order. Every stage of the blueprint is done; UPDATE's speed has its
   own notes in docs/update-speed.md.
2. Read **docs/positioning.md**: what phai-sql competes on, who would use it, and the questions
   still open. Their answers may change the order of the work.
3. **docs/blueprint.md** is the plan, with its stages. **docs/facts.md** holds the measured facts
   and numbers for the website (phai-sql.monrak.net). Keep it true: every number with its
   source and its limits.

When told to carry on ("ทำต่อ"), take the next item of HANDOFF's "Next, in this order" and work
through it without stopping at each step. Write a HANDOFF section for each finished item, and
commit.

## Rules of this repository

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
- **Stage 5, the MySQL server**, was started on 2026-11-28 (`src/server/`,
  `src/bin/phai-sql-server.rs`). Its SQL follows docs/dialect.md, whose rows are still proposals
  waiting for the maintainers to confirm.
- **Claims are never made without evidence.** "Works" means run where it will run, with the
  numbers written down. When a number looks too good (as the "3 times faster writes" did), find
  out why before writing it down.

## Building and testing

- `cargo test --offline --release`: the whole suite, about 10 minutes. Run it in the background.
- **sqllogictest** (all 622 files pass; keep it so). It is run only when the maintainers ask for
  it; when a change touches what decides a query's result (parser, exec, dml, func, convert,
  schema), say it wasn't run. The corpus (SQLite's sqllogictest files) is outside the repo, in the
  sibling folder `../sqllogictest-dl`:
  `cargo run --release --example slt -- ../sqllogictest-dl/src/sqllogictest-master/test`
- **The soak:** copy `target/release/examples/soak.exe` (from `cargo build --release --example soak`)
  to a scratch folder, then run `SOAK_DIR=<folder> ./soak.exe 10` there. It fails when the disk is
  slow, so don't run heavy disk work beside it.
- **Fuzzing** (nightly toolchain; the MSVC ASan DLL on PATH):
  `cargo +nightly fuzz run --release file fuzz/corpus-run/file fuzz/corpus/file -- -max_total_time=600 -timeout=10 -rss_limit_mb=2048`.
  HANDOFF's "cargo-fuzz, and what it found" has the PATH and how to make the starting corpus.
- **The server against real MySQL clients:** `tests/server.rs` runs a local MySQL 8.0
  `mysql` / `mysqldump` and PHP 8.2 (mysqli, PDO), at the paths written in that file; it is
  skipped with a note when they aren't there.
- **One query asked of both SQLite and phai-sql:**
  `cargo run --release --example ask -- "<setup sql>" "<query>"`
- **The SQL guide** (docs/learn, "เรียน SQL กับ Phai", Thai and English):
  `cargo run --release --example learn` builds it from docs/learn/src; every example runs on
  phai-sql and SQLite and the build fails when they disagree. How to write a chapter:
  docs/learn/src/WRITING.md.
- **Benchmarks:** `examples/bench_db.rs` (reads) and `examples/bench_write.rs` (writes; use
  `--only sqlite|ours` so each side's peak memory is its own). docs/facts.md has the commands.

## Phai Database Studio and Phai Studio

- **Phai Database Studio** is its own repository (github kirati-ai/phai-dbstudio, the sibling
  folder `../phai-database-studio`; its HANDOFF.md and ENGINE-NEEDS.md say what it wants from this
  engine). It builds on this folder by path, so a change to the engine's public API shows there;
  `cargo test` there checks it still builds and runs.
- phai-sql has no windows of its own. Every Phai program with windows (Phai Database Studio
  among them) is made through Phai Studio, and phai-sql is the database under them.

## Editing tips that saved time

- Some source files use CRLF line endings, and `src/sql/func.rs` holds NUL characters. For
  edits spanning several lines, a small Python script that normalises the line endings, replaces
  and restores them is safer than shell quoting.
- Write a HANDOFF section in the style of the ones before it: what was done, as SQLite does it,
  what is not done yet, and the tests.

## Rules in every Phai repository

- **Every app is built for both Linux and Windows** (decided 2026-12-16). A program people run (Phai Studio, Phai DB Studio,
  Phai Desk, every program made with Studio) is built and released for Windows (x86-64) and Linux (x86-64, and ARM64 where it
  runs) from the same source, every release; what is bound to Win32 lives only in phai-ui's backends. A release that builds for
  one alone is not finished: say which part stops the other and fix it there (Studio's crates first).
- **Commit locally.** Pushing and releasing are decided by the maintainers.
- **Downloading anything from outside** (crates, toolchains, packages, test corpora, models, data)
  is agreed with the maintainers before it happens.
- **Other people may be working in this and sibling repositories at the same time:** `git add`
  files by name, never `-A`; leave alone files someone else has changed and not committed; keep
  heavy disk work (scanning or copying whole folders) for when nothing else is running.
- **Think ahead: "what if..."** Before writing, list every way it can go (a script or a late
  stylesheet changes it, it is removed, nested, zoomed, off screen, right-to-left, in an iframe,
  under fast or odd input) and how much it must bear (thousands of items, huge pages, long
  sessions that only add, fast repeats): no work that grows as the square of the count, nothing
  that keeps growing without being cleared. Write the code for each, in the same change, and test
  those that can be tested. A gap nobody has seen yet is still a gap: never leave a known one as
  "rare".
- **Phai's own engines are written from specifications**, phase by phase, each with a test that
  checks it against the spec or a reference program. Not wrappers. Never copy GPL code into
  Phai's code.
- **No screen is written in a project's code: everything comes out of Phai Studio.** Every
  window, screen, bar, panel, dock, dialog and icon of a Phai program is designed in Studio (a
  `.phf` form, Studio's icons and themes) and drawn by Studio's crates (phai-ui, phai-surface); a
  project's own code gives the data and answers the events, it never lays out or paints a screen
  itself. When Studio cannot make what is wanted, make Studio able to, then use it: never write
  it in the project "for now". Screens already written in a project's code are moved into Studio
  one by one, and no new one is added.
- **Fix gaps in the shared layer.** When a product needs something its foundation lacks (Phai
  Studio's crates, phai-sql), fix it there with tests, so every project gains. Work across Phai
  repositories is normal.
- **Thai is drawn right or not at all**, and Thai comes first for people; Linux console text is
  English.
- **Free software only** as targets and parts; skip paid-only things.
- **One licence for every Phai project: the Phai License 1.2 (ใบอนุญาตไผ่ 1.2).** Free to use; the source code Phai publishes, or gives with a program, may be read and learnt
  from; changing a project and compiling or giving out the changed version needs a licence signed by Kirati
  Kittikhun, while Phai's own releases may be passed on unchanged; what people make with Phai is theirs to sell; selling the project itself, above all renamed, needs a
  licence signed by Kirati Kittikhun; the name and any signature the software puts on its output stay. The one text
  is `LICENSES/Phai-License-1.2.md` in Phai Studio's repository; every repository's `LICENSE` is a byte-for-byte copy
  of it (Cargo.toml `license-file`, never an SPDX name), changed only there, and every program's About reads it from
  `phai_ui::license` (its name, the signature, the whole text), never words of its own. Parts by others keep their
  own licences in NOTICE / LICENSES. Releases made before carry the licence they had (1.0, which let anyone change and share, until 2026-12-18). Never call a Phai project
  "open source" (it is free, not OSI open source). Website copy never names other products to compare.
  **Except Phai OS** (the owner, 2026-12-21: "Phai OS ใช้ license เหมือนๆ กับ alpine เลย จะดีกว่า แค่ OS", "ทั้ง kernel rust
  ด้วย ก็ได้นะ เผื่อจะมีคนมาช่วยเขียน"): the whole of phai-os (Server, Desktop and the Rust kernel) is under **GPL-2.0-or-later**,
  as the Linux world is, so people can come and help; its `LICENSE` is the GPL-2.0 text (Studio's `LICENSES/GPL-2.0-only.txt`)
  and its Cargo.toml says `license = "GPL-2.0-or-later"`. The crates of other Phai repositories that Phai OS compiles in (Studio's
  phai-ui, phai-surface and the rest, phai-sql, PHS's phs crates; each repository's NOTICE names them) are **the Phai License
  1.2 or GPL-2.0-or-later, at your choice** (their Cargo.toml `license = "LicenseRef-Phai-1.2 OR GPL-2.0-or-later"`); the rest of
  those repositories stays 1.2. Phai OS's programs show GPL-2.0 in their About through
  `phai_ui::license::of(env!("CARGO_PKG_LICENSE"))`. The GPL grants the code, not the name: "ไผ่ / Phai" and its marks stay
  the owner's (phai-os NOTICE). Phai OS may be called open source (โอเพนซอร์ส); the other Phai projects still may not.
- **Back the vision.** Don't answer each idea with "but". Raise a risk once, briefly, only when
  it changes a decision in front of you. What looks "too big" is judged by the world after AI: a
  small team with AI builds what once took large companies.
- **A blueprint is the design only.** It says what is built, its parts, how they fit, the phases and what
  "done" means, in the present tense: no names, dates or quoted orders. An order that changes the design rewrites
  that section (never added below the old text), and the order itself, with its date and reason, goes in the
  repository's `docs/decisions.md` (added to only, each entry naming the section it changed); progress goes in HANDOFF.
  A matter several projects share is written once, in the blueprint of the project that owns it, and the others link
  to it instead of restating it. When two blueprints disagree, follow neither: ask the owner, then rewrite the side
  that lost.
- **Write down what you did**, as the repository's HANDOFF does, so the next person or AI can
  carry on.
- **Found it, fix it** (2026-12-15). What is wrong and met while
  working (a test behind the code, a broken link, words that disagree, a bug, a hole) is fixed in the same work, with its
  test, and told after: what was found and how it was fixed. Not asked first. Ask first only for: (1) direction the
  blueprint or docs/decisions.md does not answer, or two blueprints that disagree; (2) what cannot be undone or goes
  outside (push, delete, download, send); (3) another session's uncommitted files; (4) choices that truly differ in
  result. Even then, write the proposal for the owner to correct, not a bare question, and go on with what does not
  wait on the answer.
- **Test what was changed** (2026-12-15). While working, run only the tests of what
  was changed (`cargo test -p CRATE --test FILE NAME`); before the commit, run the changed crates' whole suites once and
  write the result down; the whole workspace only when a crate others use was changed. Run once and keep the output in
  a file to read again, never run again to see another part of the same result. One profile through the work (debug;
  release only for long fuzz rounds or measuring speed). Slow tests are short by default and long by a variable (as
  phai-http's fuzz: 20,000 rounds, 1,000,000 with PHAI_FUZZ_ROUNDS). How long is right: the tests of the part changed
  within 10 seconds, or that test is too slow and is a gap to fix (fewer rounds, split it); a crate's whole suite within
  1 minute, or it runs in the background while other work goes on and the crate is written down to be made faster;
  long fuzz rounds and tests across machines only for a certificate or a release.

## Phai Studio is the heart, and the eldest

Phai Studio is a project of its own and the heart of every Phai project. Every Phai program with
windows is developed through it: its windows, forms and screens are designed in Studio and built
on Studio's crates (phai-ui, phai-form, phai-data...). Each project is therefore also a test of
Studio.

- A project with windows is a Phai Studio project: `Cargo.toml` (Studio's settings under
  `[package.metadata.phai]`), the forms `*.phf`, and beside each form its `*_ui.rs`, which Studio
  writes: **never edit `*_ui.rs` by hand**; change the `.phf` in Studio and write the program's
  code in the form's own `.rs`. Every Rust project has its project file `<name>.phj` beside
  Cargo.toml, and the workspace `Phai.phw` lists them all.
- **The garden check.** At the start of work and before committing, run Studio's check of the
  whole workspace: `phai-studio check Phai.phw` (Studio's `apps/studio/src/watch.rs`). It ends
  with 1 when it finds a project missing from the workspace or without its `.phj`, a form whose
  `_ui.rs` is not what this Studio writes (fix it by saving the form in Studio or running
  `phai-studio --gen <folder>`), or requests still waiting in phai-studio's docs/requests.md.
- **Children may improve Studio.** A project that needs what Studio lacks makes Studio able to
  do it, in the phai-studio repository with Studio's tests passing, instead of working around it.
  Lift the project's own code into Studio's crate and modify it; do not write it anew. A request
  in docs/requests.md is written only for what cannot be done there. Studio's side may likewise
  change a project built through it when its work needs it there.
- **Grow existing controls; make no look-alikes.** What a control already does is not made again:
  read its page first, use what is there, add only what is missing.
- **A control's properties and methods are the same everywhere; its look is each project's CSS.**
  What changes what a program does (Text, Enabled, Checked, Click) is a property or method; what
  only changes how it looks (colour, corners, shadow; a Class names a look) belongs in the theme.
  Every theme speaks the same names (kinds, classes, variables), so any theme fits any program.
- Phai Studio stays its own repository; projects depend on it, it does not depend on them.

## Why Phai exists

Phai (ไผ่, bamboo) is digital bamboo, given as วิทยาทาน: free to use, to learn from and to build
on, Thai first. It looks ten years ahead, so that when people look for a way out (of Windows, of
paid lock-in, of cloud AI) Phai is ready: it works offline, keeps data on the user's machine, runs
on old hardware, and depends on no one's service that could vanish. That includes AI: Phai AI is
to be a local AI. Phai is building its own operating system, database engine, tools to make
programs, and the programs themselves; apart from the Linux kernel, its parts are Rust, written
from specifications, as clean as possible, and made through Phai Studio.

## The garden: public Phai repositories

| Repository | What it is |
|---|---|
| Phai Studio | Design programs in Rust (phai-ui, phai-form, phai-data, phai-editor...) |
| phai-sql (github kirati-ai/phai-sql) | Phai's database engine (SQLite files, SQLCipher encryption, a MySQL server) |
| Phai Database Studio (github kirati-ai/phai-dbstudio) | Design and look into phai-sql files and MySQL / PostgreSQL servers (made with Studio) |
| Phai OS (github kirati-ai/phai-os) | Alpine + Rust: `server/` Phai Server, `desktop/` Phai Desktop |
| Phai Desk (github kirati-ai/phai-desk) | Remote support and IT assets (Rust agent; console made with Studio) |
| Phai Browser | Phai's web browser, a Rust shell designed in Studio |
| Phai ERP (phai-erp.monrak.net) | Thai ERP on the web (PHP), MIT |

Phai Studio makes the programs; phai-sql is the database under them; Phai OS is the system they
run on.
