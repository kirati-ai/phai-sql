# Phai SQL on macOS: the plan (not started)

> **สรุปภาษาไทย:** แผนทำ Phai SQL บน macOS ยังไม่ลงมือ (เจ้านาย 2026-12-04: "เขียนเป็นแผนไว้ ยังไม่ทำนะ")
> ทำหลัง Linux เพราะใช้ทางเดียวกันเกือบทั้งหมด (ล็อกไฟล์แบบ unix, unix socket, TLS ที่เลือกให้ Linux)
> build บนเครื่อง Windows นี้ไม่ได้ ต้อง build บน Mac จริง หรือใช้เครื่อง Mac ของ GitHub Actions
> (ฟรีเพราะ repo เป็น public แล้ว) ข้อที่ต้องแก้ในโค้ดมี 4 ข้อ (ข้อ 2) และเสร็จเมื่อผ่านเกณฑ์ในข้อ 5

Written 2026-12-04, at the owner's word: write the plan, don't do it yet. It comes after the
Linux release (HANDOFF "Next"), because macOS takes the same unix paths and the same TLS.

## 1. Where it stands

- **Never built, never run on a Mac.** The code has no `target_os = "macos"` branch; macOS falls
  into the `cfg(unix)` paths written for Linux, and into the "elsewhere" branches beside them.
- It cannot be built here: a macOS binary needs Apple's SDK and linker, which run only on macOS.

## 2. What the code needs on macOS (found by reading the `cfg` branches, 2026-12-04)

1. **File locks** (`src/storage.rs`, `unix_lock`): Linux uses open-file-description locks
   (`F_OFD_SETLK`); macOS has none, so it gets classic POSIX locks (`F_SETLK`). Those belong to
   the process: two connections to one file in one program share them, and closing either drops
   both's locks. SQLite's os_unix.c solves this with its inode table (`unixInodeInfo`: one lock
   state per file per process, connections counted, closes deferred while locks are held).
   phai-sql needs the same table on macOS, or it must refuse a second connection to a file in one
   process with `Error::Unsupported`. **To decide when the work starts;** the inode table is
   SQLite's own answer and the one that keeps SQLite and phai-sql sharing a file.
2. **Flushing** (`FileStorage::sync`): `sync_all` (fsync) on macOS. On macOS fsync does not ask
   the drive to empty its cache; `F_FULLFSYNC` does. SQLite uses plain fsync by default and
   `F_FULLFSYNC` only under `PRAGMA fullfsync` / `checkpoint_fullfsync`. Do the same, and check
   whether those pragmas are refused today.
3. **The stack check** (`src/stack.rs`): `bounds()` is `None` outside Windows, Linux and
   Android, so deep recursion (a long expression, nested subqueries) is not caught before the
   stack runs out. macOS gives the stack with `pthread_get_stackaddr_np` and
   `pthread_get_stacksize_np` (libc has both).
4. **Key slots** (`src/keyslots.rs`): the Windows-user slot (DPAPI) is Windows only, as on
   Linux. An encrypted database opens on macOS by password or recovery key; the server's
   unattended opening waits for the key-file slot (docs/server-encryption.md, step 4), the
   same as Linux. The macOS Keychain is an Apple-only API: not planned.

Already the same as Linux and expected to work: `localtime_r` for local time (datetime.rs), the
unix socket of the server, the -shm read with system calls (the memory view is Windows only).

## 3. Building: two ways

**A. GitHub Actions** (free for a public repository; the repository is public since 2026-12-03).
- One workflow file, `.github/workflows/macos.yml`, run by hand (`workflow_dispatch`) at first:
  - runners `macos-14` (Apple silicon, aarch64-apple-darwin) and `macos-13` (Intel,
    x86_64-apple-darwin);
  - `cargo build --release --bin phai-sql-server`, `cargo test --release` (rusqlite's bundled
    SQLite builds with Apple's clang there), the soak for 10 minutes (`examples/soak.rs`);
  - the two binaries and the logs kept as the run's artifacts.
- It is someone else's service: use it to build and test, never as the only way to make a
  release. Everything it does must also run on a Mac with the same commands.
- Note: a workflow on GitHub runs on push only when we set it so; start by hand.

**B. A Mac** (if the owner has or borrows one): Rust through rustup, then the same commands as A.

## 4. Giving it to people

- A `.tar.gz` per architecture (aarch64, x86_64), as Linux, with SHA-256 sums and a README.
- **Gatekeeper:** a binary downloaded in a browser is quarantined and macOS refuses to open it
  unsigned. Signing and notarizing need a paid Apple Developer membership, which Phai's rules
  skip (free software only). So: say in the README to run
  `xattr -d com.apple.quarantine phai-sql-server` once, or install with `curl` (not
  quarantined). A Homebrew tap (free) can come later.
- A launchd plist (`~/Library/LaunchAgents`) to start the server at login, as the Linux service
  files do.

## 5. Done when

- `cargo test --release` passes on both macOS architectures, every test as on Windows.
- The soak runs 60 minutes on macOS with SQLite writing beside it, and both files pass
  `PRAGMA integrity_check`.
- The system's own `sqlite3` and phai-sql use one file at once (the locks, item 2.1).
- The server answers the mysql client and PHP (mysqli, PDO) over TCP and the unix socket.
- docs/facts.md says what was measured on which Mac.
