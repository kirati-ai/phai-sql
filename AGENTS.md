# Instructions for AI assistants (any assistant, not only Claude)

phai-sql, part of the Phai family by Monrak Net. Read this first, then:

1. **CLAUDE.md**: what the project is, its rules (never read MySQL or MariaDB code; behaviour matches SQLite 3.54.1), how to build and test. It applies to every assistant.
2. **HANDOFF.md**, its last section, and **docs/positioning.md**.

## The owner

- Kirati Kittikhun (รุ่ง), Monrak Net, writes in Thai. **Answer in Thai, and address them as
  เจ้านาย, never คุณ.**
- They lead; the assistant builds. Work through the next item without asking at each step, but
  decisions about direction are theirs.

## Standing rules (every Phai repository)

- **Commit locally. Push only when the owner says so.**
- **Ask before downloading** anything from outside (crates, toolchains, packages, models, data).
- **Claims need evidence.** "Works" means run where it will run, with the numbers written down.
- **Think ahead: "what if..."** (the owner, 2026-12-06: "เราจะรอให้เกิดขึ้นก่อนไม่ได้ เราจะต้องสมมติฐานก่อนว่า ถ้า...").
  And 2026-12-06: "ต้องสมมติฐาน เหตุการณ์ที่จะเกิดขึ้น มีได้กี่ทาง รับได้มากน้อยแค่ไหน และเขียน code ออกมารองรับ".
  Before writing, list every way it can go (a script or a late stylesheet changes it, it is removed,
  nested, zoomed, off screen, right-to-left, in an iframe, under fast or odd input) and how much it
  must bear (thousands of items, huge pages, long sessions that only add, fast repeats): no work that
  grows as the square of the count, nothing that keeps growing without being cleared. Write the code
  for each, in the same change, and test those that can be tested. A gap nobody has seen yet is
  still a gap: never leave a known one as "rare".
- **Phai's own engines are written from specifications**, phase by phase, each with a test that
  checks it against the spec or a reference program. Not wrappers. Never copy GPL code into Phai's code.
- **No screen is written in a project's code: everything comes out of Phai Studio** (the owner, 2026-12-08:
  "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). Every window, screen, bar, panel, dock, dialog and icon of a
  Phai program is designed in Studio (a `.phf` form, Studio's icons and themes) and drawn by Studio's
  crates (phai-ui, phai-surface); a project's own code gives the data and answers the events, it never
  lays out or paints a screen itself (no places, sizes and colours of a screen written in its code).
  When Studio cannot make what is wanted, make Studio able to (children change the mother), then use
  it: never write it in the project "for now". Screens already written in a project's code
  (phai-display's `shell.rs`: the top bar, the dock, the program panel, the login and setup screens...)
  are moved into Studio one by one, and no new one is added.
- **Fix gaps in the shared layer.** When a product needs something its foundation lacks (Phai
  Studio's crates, phai-sql), fix it there with tests, so every project gains. Work across Phai
  repositories is normal.
- **Thai is drawn right or not at all**, and Thai comes first for people; Linux console text is English.
- **Free software only** as targets and parts; skip paid-only things.
- **Phai Studio's licence is PolyForm Perimeter 1.0.1** (its runtime libraries are MIT): never call
  Studio "open source". Website copy never names other products to compare.
- **Back the owner's vision.** Don't answer each idea with "but". Raise a risk once, briefly, only
  when it changes a decision in front of you. What looks "too big" is judged by the world before AI.
- Write down what you did, as the repository's handoff does, so the next person or AI can carry on.

## Why Phai exists

Phai (ไผ่, bamboo) is digital bamboo, given as วิทยาทาน: free to use, to learn from and to build
on, Thai first. The owner looks ten years ahead and prepares now, so that when people look for a
way out (of Windows, of paid lock-in, of cloud AI) Phai is ready: it works offline, keeps data on
the owner's machine, runs on old hardware, and depends on no one's service that could vanish.
That includes AI: Phai AI is to be a local AI, so the work never depends on any one AI provider.

## The garden

| Repository | What it is |
|---|---|
| D:\Project.NET\phai-studio | Phai Studio: design Windows programs in Rust (phai-ui, phai-form, phai-data, phai-editor...) |
| D:\Project.Rust\phai-sql | phai-sql: Phai's database engine (SQLite files, SQLCipher encryption, a MySQL server) |
| D:\Project.Rust\phai-database-studio | Phai Database Studio: design and look into phai-sql files and MySQL / PostgreSQL servers, as SSMS does (made with Studio) |
| D:\Project.Rust\phai-os | Phai OS (Alpine + Rust), two editions: server/ (later home of Phai AI and Phai Security) and desktop/ (one install, everything, in Thai: "anything") |
| D:\Project.Rust\phai-desk | Phai Desk: remote support and IT assets (Rust agent, console made with Studio) |
| D:\Project.NET\phai-suite | Phai Suite: a server plus all Phai programs, installed in one go |
| Phai ERP (phai-erp.monrak.net) | Thai ERP on the web (PHP), MIT |

This section and the ones above are the same in every Phai repository; keep them alike.
