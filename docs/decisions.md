# Decisions: phai-sql

The orders that shaped docs/blueprint.md, with their dates and the section each changed. Added
to only. The blueprint itself says the design in the present tense; what is built is in
HANDOFF.md.

## 2026-11-26: the blueprint written, in place of redb and GlueSQL
- Section: the top of the blueprint.
- Word for word: "Written 2026-11-26 at the owner's word, in Phai Studio's repository, where it
  replaced a plan that put redb and GlueSQL under Phai. On 2026-11-27 it moved here, into the
  engine's own project (D:\Project.Rust\phai-sql)."

## 2026-11-26: field encryption with the user's key, kept for later
- Section: "Field encryption with the user's key".
- Word for word: "(written down 2026-11-26, set aside for later)" and "The owner asked for this to
  be written down and kept for later. It is not in any stage yet."
- Also, in the stage table of 2026-12-02: "field encryption with the user's key (set aside by the
  owner)".

## 2026-11-27: an outside review, and the answers that bind the stages
- Section: "The core, masking and the dialect: rules that bind the stages" (until now "A review of
  this blueprint (2026-11-27) and what was decided").
- Word for word: "An outside review marked the plan down on three points. Each is answered here,
  and each answer binds the stages below." / "**1. The scope is too big.** True of the plan as
  written: stages 1 to 4.5 alone are the size of a team's year, and the MySQL server, phpMyAdmin
  and WebAssembly come after them." / "**2. Two holes in the design.**" / "**3. MySQL's SQL over
  SQLite's behaviour.** The plan didn't say how the differences are handled. Before stage 5
  starts, a **dialect contract** is written: one table, with each difference and its decision."

## 2026-11-29: exact-match search on a private column, when allowed
- Sections: "AI agents and private data" (the Masking row) and rule 2 of "The core, masking and
  the dialect".
- Word for word: "The owner can allow exact-match search per column, with a limit on lookups per
  minute" and "The owner's per-column exact-match exception stays, with its rate limit."

## 2026-11-29: phpMyAdmin 5.2.3 from D:\DesktopServer, no Docker
- Section: "Stage 6: phpMyAdmin", its "Done when".
- Word for word: "(the owner, 2026-11-29: the 5.2.3 in `D:\DesktopServer` is enough, Docker not
  needed)" and, in the stage table: "5.2.3 from `D:\DesktopServer` (Docker not needed, the owner's
  word)".

## 2026-11-29 and 2026-12-02: COLLATE THAI in queries; an index on it waits
- Section: "After that, when people ask" (the Thai collation) and "Why not a format of our own".
- Word for word: "(Done 2026-11-29 for queries, `COLLATE THAI`; refused in a stored table or index
  until the owner decides.)" and, in the stage table: "an index on COLLATE THAI (the owner's call:
  proposed as an opt-in, Phai-only file)".
- Since 2026-12-15 the family's rule (below, blueprint-conflicts.md 15) says how such an index is
  made if it ever is: chosen on purpose, rebuilt from the table.

## 2026-12-02: the Thai word list may be downloaded
- Section: "Stage 7: search", item 4 (the Thai word-splitting tokenizer).
- Word for word: "Thai word splitting (the word list's download approved 2026-12-02)".

## 2026-12-15: the family's blueprint decisions (D:\Project.Rust\blueprint-conflicts.md)
The owner, 2026-12-15, on the whole list: "ตามเสนอทั้งหมด". What it changed here:
- **3, AI in programs:** stage 7 is search only; no model, no `ai_*` functions, no AI feature
  (commit 3ce5207).
- **4, crypto and TLS:** one `phai-crypto` and one `phai-tls`, owned by phai-os; phai-sql's
  RustCrypto and rustls give way to them once their certificates are whole. Sections "How it is
  built", stage 4.5, stage 5.
- **4ก / 4ข, the doors:** phai-sql's server is a door; it carries a certificate by phai-os
  docs/cert/README.md (specification tests, constant time, limits, fuzz, the programs people use)
  and is no machine's main way in until it is whole. No outside reader is required (the owner,
  2026-12-15; commit b04e724). Section: stage 5.
- **15, Phai's own formats:** the default is the open format (a `.phdb` is a plain SQLite file);
  Phai's extra parts are rebuilt from the main file. Sections "Why not a format of our own", the
  Thai collation, stage 7 item 4.
- **20, contradictions inside this blueprint:** the crate's paths (`apps/phai-sql-server` became
  `src/bin/phai-sql-server.rs`), the server no longer "later", rusqlite only a test dependency
  (rule 4 of "Rules that keep data safe", "Inside Studio and phai-data").
- **"A blueprint is the design only"** (D:\Project.Rust\CLAUDE.md, 2026-12-15): the orders above
  moved here, the status of each stage to HANDOFF.md.

## 2026-12-16: an engine certificate, starting with SQLite's limits
- Section: "The standards it follows, and its certificate" (new); the tests table gained
  `tests/limits.rs`.
- The owner asked which standards users can be told phai-sql follows ("ในส่วนของ database เราพอจะหา
  standard หรือ อะไรมารองรับได้ไหม ... ว่าเราทำตาม standard นี้ เพื่อความมั่นใจสำหรับ user"), then:
  "เริ่มทำใบรับรองจากส่วนขีดจำกัดเลย และใส่ไว้ใน blueprint ด้วย ว่าเราได้ทำตามมาตรฐานแล้ว และตรวจสอบด้วย
  หมดทุกข้อหรือยัง".
- Why: users trust a claim they can check; each standard is named with the test that proves it,
  in docs/cert/engine.md, in the form of the family's door certificates.

## 2026-12-18: the Phai License 1.1
- Section: "How it is built" (the licence line).
- The owner changed point 2 of the one Phai licence: the source is open to read and to learn from; changing the
  project and compiling or giving out the changed version needs a licence the owner signs; Phai's own releases
  may be passed on free, unchanged. Point 3 (what people make with Phai is theirs, the libraries go with it) stays.
- Why: the owner gives the source to be read, not to be changed, built and handed out by others. What came out
  under 1.0 (2026-12-17 to 2026-12-18) keeps 1.0.
