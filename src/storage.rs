//! What the pages are read from and written to: a file, or bytes in memory (tests, fuzzing,
//! later the browser's OPFS). Files take the locks SQLite takes, so other programs can use them at
//! the same time.

use std::cell::{Cell, RefCell};
use std::io;

/// Writes `buf` at `offset` in one write: a run of pages, or of WAL frames, side by side. While
/// the crash test is armed (`testing`), in one write per `piece` bytes instead, so that a cut
/// can land between any two pages of the run, as a power cut may - the run itself is built and
/// placed the same way either way.
pub(crate) fn write_run(file: &dyn Storage, offset: u64, buf: &[u8], piece: usize) -> io::Result<()> {
    if crate::testing::is_active() {
        let mut off = offset;
        for p in buf.chunks(piece.max(1)) {
            file.write_at(off, p)?;
            off += p.len() as u64;
        }
        Ok(())
    } else {
        file.write_at(offset, buf)
    }
}

/// SQLite's locks on a database file (sqlite.org/lockingv3.html), in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lock {
    None,
    /// Reading: any number may hold it.
    Shared,
    /// About to write: one at a time, readers still welcome.
    Reserved,
    /// Writing the file: no one else.
    Exclusive,
}

fn read_only() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "opened for reading only")
}

/// Bytes that can be read at any offset, and written when opened for writing.
pub trait Storage {
    /// Fills `buf` from `offset`, or fails with `UnexpectedEof` past the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    fn len(&self) -> io::Result<u64>;
    fn write_at(&self, _offset: u64, _buf: &[u8]) -> io::Result<()> {
        Err(read_only())
    }
    fn set_len(&self, _len: u64) -> io::Result<()> {
        Err(read_only())
    }
    /// Waits until what was written is on the disk.
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
    fn writable(&self) -> bool {
        false
    }
    /// Tries once to raise this handle's lock to `level`. False: another program holds a lock
    /// in the way (busy).
    fn lock(&self, _level: Lock) -> io::Result<bool> {
        Ok(true)
    }
    /// Lowers this handle's lock to `level`.
    fn unlock(&self, _level: Lock) -> io::Result<()> {
        Ok(())
    }
    /// Whether another program holds the RESERVED lock (a hot journal is only hot without one).
    fn reserved_elsewhere(&self) -> io::Result<bool> {
        Ok(false)
    }
}

// The bytes SQLite locks, past 1 GB so they never hold data: PENDING, RESERVED, then a 510-byte
// range for SHARED.
#[cfg(any(windows, unix))]
const PENDING_BYTE: u64 = 0x4000_0000;
#[cfg(any(windows, unix))]
const RESERVED_BYTE: u64 = PENDING_BYTE + 1;
#[cfg(any(windows, unix))]
const SHARED_FIRST: u64 = PENDING_BYTE + 2;
#[cfg(any(windows, unix))]
const SHARED_SIZE: u64 = 510;

/// A lock on unix: read (shared), write (exclusive), or none.
#[cfg(unix)]
#[derive(Clone, Copy)]
enum Fl {
    Read,
    Write,
    Unlock,
}

/// A byte range locked or unlocked with fcntl, as SQLite's os_unix.c does, on the same bytes.
/// On Linux and Android these are open-file-description locks: each open file is its own owner,
/// so two connections in one process exclude each other, closing one doesn't drop the other's
/// locks, and they still conflict with SQLite's classic POSIX locks. Elsewhere they are classic
/// POSIX locks, owned by the process: there, one connection per file per process.
#[cfg(unix)]
fn unix_lock(file: &std::fs::File, off: u64, len: u64, kind: Fl) -> bool {
    use std::os::unix::io::AsRawFd;
    let mut fl: libc::flock = unsafe { std::mem::zeroed() };
    fl.l_type = match kind {
        Fl::Read => libc::F_RDLCK,
        Fl::Write => libc::F_WRLCK,
        Fl::Unlock => libc::F_UNLCK,
    } as _;
    fl.l_whence = libc::SEEK_SET as _;
    fl.l_start = off as libc::off_t;
    fl.l_len = len as libc::off_t;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let cmd = libc::F_OFD_SETLK;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let cmd = libc::F_SETLK;
    unsafe { libc::fcntl(file.as_raw_fd(), cmd, &mut fl) != -1 }
}

/// The first bytes of a file (the -shm's header and read marks) mapped read-only into memory, as
/// SQLite's os_win.c maps its wal-index: reading them is then a memory read, where ReadFile was two
/// system calls on every statement in WAL mode. Coherent with the WriteFile calls that change
/// them, here or in another program, as SQLite's own mixing of the two relies on. The -shm is
/// never cut while a connection holds its DMS lock, which every connection with a view holds.
#[cfg(windows)]
pub(crate) struct MappedHead {
    map: windows_sys::Win32::Foundation::HANDLE,
    view: windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

#[cfg(windows)]
impl MappedHead {
    /// Copies the first `out.len()` bytes; another program may be changing them meanwhile, so
    /// each word is read once (volatile) and the caller checks what it got, as with ReadFile.
    #[inline]
    pub(crate) fn copy_to(&self, out: &mut [u8]) {
        assert!(out.len() <= self.len);
        let p = self.view.Value as *const u8;
        let mut i = 0usize;
        while i + 8 <= out.len() {
            // SAFETY: `i + 8 <= out.len() <= self.len`, `read_unaligned` + volatile via `u64` pointer
            // when aligned or bytewise otherwise; `view.Value` is page-aligned by `MapViewOfFile`.
            let w = unsafe { std::ptr::read_volatile(p.add(i) as *const u64) };
            out[i..i + 8].copy_from_slice(&w.to_ne_bytes());
            i += 8;
        }
        while i < out.len() {
            // SAFETY: the view is `len` bytes long and lives as long as `self`.
            out[i] = unsafe { std::ptr::read_volatile(p.add(i)) };
            i += 1;
        }
    }
}

#[cfg(windows)]
impl Drop for MappedHead {
    fn drop(&mut self) {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Memory::UnmapViewOfFile};
        // SAFETY: both were made by map_head and are released once, here.
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.map);
        }
    }
}

#[cfg(windows)]
impl FileStorage {
    /// The file's first `len` bytes as a read-only view, if the file holds that many.
    pub(crate) fn map_head(&self, len: usize) -> Option<MappedHead> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{Foundation::CloseHandle, System::Memory::{CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY}};
        if self.len().ok()? < len as u64 {
            return None;
        }
        // SAFETY: the handle is this open file's; a null name and attributes are allowed.
        let map = unsafe { CreateFileMappingW(self.file.as_raw_handle() as _, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()) };
        if map.is_null() {
            return None;
        }
        // SAFETY: `map` is the mapping just made; `len` is within the file's length.
        let view = unsafe { MapViewOfFile(map, FILE_MAP_READ, 0, 0, len) };
        if view.Value.is_null() {
            // SAFETY: made above, not used again.
            unsafe { CloseHandle(map) };
            return None;
        }
        Some(MappedHead { map, view, len })
    }
}

/// A byte range locked or unlocked with LockFileEx / UnlockFileEx, as SQLite's os_win.c does.
#[cfg(windows)]
fn win_lock(file: &std::fs::File, off: u64, len: u64, exclusive: bool) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY};
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.Anonymous.Anonymous.Offset = off as u32;
    ov.Anonymous.Anonymous.OffsetHigh = (off >> 32) as u32;
    let flags = LOCKFILE_FAIL_IMMEDIATELY | if exclusive { LOCKFILE_EXCLUSIVE_LOCK } else { 0 };
    unsafe { LockFileEx(file.as_raw_handle() as _, flags, 0, len as u32, (len >> 32) as u32, &mut ov) != 0 }
}

#[cfg(windows)]
fn win_unlock(file: &std::fs::File, off: u64, len: u64) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::UnlockFileEx;
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.Anonymous.Anonymous.Offset = off as u32;
    ov.Anonymous.Anonymous.OffsetHigh = (off >> 32) as u32;
    unsafe {
        UnlockFileEx(file.as_raw_handle() as _, 0, len as u32, (len >> 32) as u32, &mut ov);
    }
}

/// The length of a file, or None if there is none: asked of the file system without opening the
/// file (GetFileAttributesExW, as SQLite's xAccess), which is what makes looking for a hot journal
/// before every read cheap.
#[cfg(windows)]
pub(crate) fn file_len(path: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesExW, GetFileExInfoStandard, WIN32_FILE_ATTRIBUTE_DATA};
    let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    let mut stack = [0u16; 260];
    let mut n = 0usize;
    let mut fits = true;
    for u in path.as_os_str().encode_wide() {
        if n + 1 >= stack.len() {
            fits = false;
            break;
        }
        stack[n] = u;
        n += 1;
    }
    let ok = if fits {
        stack[n] = 0;
        unsafe { GetFileAttributesExW(stack.as_ptr(), GetFileExInfoStandard, &mut data as *mut _ as *mut _) }
    } else {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe { GetFileAttributesExW(wide.as_ptr(), GetFileExInfoStandard, &mut data as *mut _ as *mut _) }
    };
    (ok != 0).then(|| (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow))
}

#[cfg(unix)]
pub(crate) fn file_len(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// A file on disk.
#[cfg(any(windows, unix))]
pub struct FileStorage {
    file: std::fs::File,
    writable: bool,
    lock: Cell<Lock>,
    /// Holding PENDING: on the way to EXCLUSIVE, new readers kept out.
    pending: Cell<bool>,
    /// A journal or WAL just opened to be made: the folder that holds it, to be flushed once with
    /// the file's first flush, as SQLite's unixSync does for a file opened with UNIXFILE_DIRSYNC
    /// (else a power cut could lose the file's name though its bytes were on the disk).
    dir_sync: std::cell::RefCell<Option<std::path::PathBuf>>,
}

#[cfg(any(windows, unix))]
impl FileStorage {
    pub fn open_read_only(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::File::open(path)?, writable: false, lock: Cell::new(Lock::None), pending: Cell::new(false), dir_sync: std::cell::RefCell::new(None) })
    }

    pub fn open_read_write(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::OpenOptions::new().read(true).write(true).open(path)?, writable: true, lock: Cell::new(Lock::None), pending: Cell::new(false), dir_sync: std::cell::RefCell::new(None) })
    }

    /// The -shm file of a database in WAL mode: read and written, made if it isn't there.
    pub(crate) fn open_shared_memory(path: &std::path::Path) -> io::Result<FileStorage> {
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        Ok(FileStorage { file, writable: true, lock: Cell::new(Lock::None), pending: Cell::new(false), dir_sync: std::cell::RefCell::new(None) })
    }

    /// A file read and written, made if it isn't there (the -wal when this connection writes).
    pub(crate) fn open_or_create(path: &std::path::Path) -> io::Result<FileStorage> {
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        Ok(FileStorage { file, writable: true, lock: Cell::new(Lock::None), pending: Cell::new(false), dir_sync: std::cell::RefCell::new(None) })
    }

    /// Empties the file (the -shm, when this is the first connection).
    pub(crate) fn clear(&self) -> io::Result<()> {
        self.file.set_len(0)
    }

    /// Writes without counting for the crash test (the -shm, which is not what a power cut is
    /// about); after the planned cut it fails like every other write.
    pub(crate) fn write_raw(&self, offset: u64, buf: &[u8]) -> io::Result<()> {
        crate::testing::before_other()?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(&self.file, buf, offset)?;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(&self.file, buf, offset)?;
        if n != buf.len() {
            return Err(io::Error::other("short write"));
        }
        Ok(())
    }

    /// Tries once to lock bytes of the file (the -shm's locks), shared or exclusive.
    pub(crate) fn lock_bytes(&self, off: u64, len: u64, exclusive: bool) -> bool {
        #[cfg(windows)]
        return win_lock(&self.file, off, len, exclusive);
        #[cfg(unix)]
        return unix_lock(&self.file, off, len, if exclusive { Fl::Write } else { Fl::Read });
    }

    pub(crate) fn unlock_bytes(&self, off: u64, len: u64) {
        #[cfg(windows)]
        win_unlock(&self.file, off, len);
        #[cfg(unix)]
        unix_lock(&self.file, off, len, Fl::Unlock);
    }

    /// A new file (it must not exist yet).
    pub fn create_new(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(path)?, writable: true, lock: Cell::new(Lock::None), pending: Cell::new(false), dir_sync: std::cell::RefCell::new(None) })
    }

    /// Creates or truncates a file for reading and writing in a single open (a journal: its
    /// folder is flushed with its first flush, as SQLite does for a journal it opens to make).
    pub(crate) fn create_truncated(path: &std::path::Path) -> io::Result<FileStorage> {
        let f = FileStorage { file: std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?, writable: true, lock: Cell::new(Lock::None), pending: Cell::new(false), dir_sync: std::cell::RefCell::new(None) };
        f.sync_dir_later(path);
        Ok(f)
    }

    /// The folder holding `path` is flushed once, with this file's next flush (Unix: a new
    /// directory entry is only safe once its folder is on the disk; Windows' NTFS needs nothing).
    pub(crate) fn sync_dir_later(&self, path: &std::path::Path) {
        #[cfg(unix)]
        {
            let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
            *self.dir_sync.borrow_mut() = Some(dir.to_path_buf());
        }
        #[cfg(not(unix))]
        let _ = path;
    }
}

#[cfg(any(windows, unix))]
impl Storage for FileStorage {
    fn read_at(&self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            #[cfg(windows)]
            let n = std::os::windows::fs::FileExt::seek_read(&self.file, buf, offset)?;
            #[cfg(unix)]
            let n = std::os::unix::fs::FileExt::read_at(&self.file, buf, offset)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the file"));
            }
            offset += n as u64;
            buf = &mut std::mem::take(&mut buf)[n..];
        }
        Ok(())
    }

    fn len(&self) -> io::Result<u64> {
        // Seeking to the end gives the length in one light call (metadata() asks the file system
        // for everything about the file). Reads and writes here say their own offsets, so the
        // file's position is never relied on.
        use std::io::Seek;
        (&self.file).seek(io::SeekFrom::End(0))
    }

    fn write_at(&self, mut offset: u64, mut buf: &[u8]) -> io::Result<()> {
        if !self.writable {
            return Err(read_only());
        }
        crate::testing::before_write(&mut buf)?;
        while !buf.is_empty() {
            #[cfg(windows)]
            let n = std::os::windows::fs::FileExt::seek_write(&self.file, buf, offset)?;
            #[cfg(unix)]
            let n = std::os::unix::fs::FileExt::write_at(&self.file, buf, offset)?;
            offset += n as u64;
            buf = &buf[n..];
        }
        crate::testing::after_write()
    }

    fn set_len(&self, len: u64) -> io::Result<()> {
        if !self.writable {
            return Err(read_only());
        }
        crate::testing::before_other()?;
        self.file.set_len(len)
    }

    fn sync(&self) -> io::Result<()> {
        if !self.writable {
            return Ok(());
        }
        crate::testing::before_other()?;
        // Linux: fdatasync, as SQLite's unixSync calls it (os_unix.c full_fsync; an fsync only in a
        // build without HAVE_FDATASYNC). It flushes the data and the size, all that is needed to
        // read the file back; it leaves out the timestamps, which on ext4 cost a journal commit of
        // their own at every commit into a WAL already of its size (measured: 10 ms against 4.6).
        #[cfg(any(target_os = "linux", target_os = "android"))]
        self.file.sync_data()?;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        self.file.sync_all()?;
        // Once, the folder of a journal or WAL just made; an error there is ignored, as SQLite
        // ignores it (some systems can't flush a folder).
        if let Some(dir) = self.dir_sync.borrow_mut().take() {
            if let Ok(d) = std::fs::File::open(&dir) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    }

    fn writable(&self) -> bool {
        self.writable
    }

    #[cfg(windows)]
    fn lock(&self, level: Lock) -> io::Result<bool> {
        // Each lock taken at a higher level counts (Table_locks_immediate, with the waits).
        let before = self.lock.get();
        let r = (|| -> io::Result<bool> {
            let f = &self.file;
            if self.lock.get() == Lock::None && level >= Lock::Shared {
                // SHARED: through PENDING, so a writer waiting for EXCLUSIVE keeps new readers out.
                if !win_lock(f, PENDING_BYTE, 1, true) {
                    return Ok(false);
                }
                let ok = win_lock(f, SHARED_FIRST, SHARED_SIZE, false);
                win_unlock(f, PENDING_BYTE, 1);
                if !ok {
                    return Ok(false);
                }
                self.lock.set(Lock::Shared);
            }
            if self.lock.get() == Lock::Shared && level >= Lock::Reserved {
                if !win_lock(f, RESERVED_BYTE, 1, true) {
                    return Ok(false);
                }
                self.lock.set(Lock::Reserved);
            }
            if self.lock.get() == Lock::Reserved && level == Lock::Exclusive {
                if !self.pending.get() {
                    if !win_lock(f, PENDING_BYTE, 1, true) {
                        return Ok(false);
                    }
                    self.pending.set(true);
                }
                // Trade the shared hold for the whole range, exclusive; if readers are still there,
                // take the shared one back and try again later (PENDING stays, new readers wait).
                win_unlock(f, SHARED_FIRST, SHARED_SIZE);
                if !win_lock(f, SHARED_FIRST, SHARED_SIZE, true) {
                    if !win_lock(f, SHARED_FIRST, SHARED_SIZE, false) {
                        return Err(io::Error::other("lost the shared lock"));
                    }
                    return Ok(false);
                }
                self.lock.set(Lock::Exclusive);
            }
            Ok(true)

        })();
        if matches!(r, Ok(true)) && level > before {
            crate::counters::add(&crate::counters::LOCKS_TAKEN, 1);
        }
        r
    }

    #[cfg(windows)]
    fn unlock(&self, level: Lock) -> io::Result<()> {
        let f = &self.file;
        let cur = self.lock.get();
        if level >= cur {
            return Ok(());
        }
        if cur == Lock::Exclusive {
            win_unlock(f, SHARED_FIRST, SHARED_SIZE);
            if level >= Lock::Shared && !win_lock(f, SHARED_FIRST, SHARED_SIZE, false) {
                return Err(io::Error::other("could not keep a shared lock"));
            }
        }
        if cur >= Lock::Reserved && level < Lock::Reserved {
            win_unlock(f, RESERVED_BYTE, 1);
        }
        if level == Lock::None && cur >= Lock::Shared && cur != Lock::Exclusive {
            win_unlock(f, SHARED_FIRST, SHARED_SIZE);
        }
        if self.pending.get() {
            win_unlock(f, PENDING_BYTE, 1);
            self.pending.set(false);
        }
        self.lock.set(level);
        Ok(())
    }

    /// os_unix.c's steps: SHARED through a *read* lock on PENDING (so readers can start together,
    /// and a writer holding PENDING keeps them out); EXCLUSIVE turns the read lock on the SHARED
    /// range into a write lock, which fcntl does in place and leaves as it was when readers are
    /// still there.
    #[cfg(unix)]
    fn lock(&self, level: Lock) -> io::Result<bool> {
        // Each lock taken at a higher level counts (Table_locks_immediate, with the waits).
        let before = self.lock.get();
        let r = (|| -> io::Result<bool> {
            let f = &self.file;
            if self.lock.get() == Lock::None && level >= Lock::Shared {
                if !unix_lock(f, PENDING_BYTE, 1, Fl::Read) {
                    return Ok(false);
                }
                let ok = unix_lock(f, SHARED_FIRST, SHARED_SIZE, Fl::Read);
                unix_lock(f, PENDING_BYTE, 1, Fl::Unlock);
                if !ok {
                    return Ok(false);
                }
                self.lock.set(Lock::Shared);
            }
            if self.lock.get() == Lock::Shared && level >= Lock::Reserved {
                if !unix_lock(f, RESERVED_BYTE, 1, Fl::Write) {
                    return Ok(false);
                }
                self.lock.set(Lock::Reserved);
            }
            if self.lock.get() == Lock::Reserved && level == Lock::Exclusive {
                if !self.pending.get() {
                    if !unix_lock(f, PENDING_BYTE, 1, Fl::Write) {
                        return Ok(false);
                    }
                    self.pending.set(true);
                }
                if !unix_lock(f, SHARED_FIRST, SHARED_SIZE, Fl::Write) {
                    return Ok(false);
                }
                self.lock.set(Lock::Exclusive);
            }
            Ok(true)

        })();
        if matches!(r, Ok(true)) && level > before {
            crate::counters::add(&crate::counters::LOCKS_TAKEN, 1);
        }
        r
    }

    #[cfg(unix)]
    fn unlock(&self, level: Lock) -> io::Result<()> {
        let f = &self.file;
        let cur = self.lock.get();
        if level >= cur {
            return Ok(());
        }
        if cur == Lock::Exclusive && level >= Lock::Shared && !unix_lock(f, SHARED_FIRST, SHARED_SIZE, Fl::Read) {
            return Err(io::Error::other("could not keep a shared lock"));
        }
        if cur >= Lock::Reserved && level < Lock::Reserved {
            unix_lock(f, RESERVED_BYTE, 1, Fl::Unlock);
        }
        if level == Lock::None {
            unix_lock(f, SHARED_FIRST, SHARED_SIZE, Fl::Unlock);
        }
        if self.pending.get() {
            unix_lock(f, PENDING_BYTE, 1, Fl::Unlock);
            self.pending.set(false);
        }
        self.lock.set(level);
        Ok(())
    }

    #[cfg(unix)]
    fn reserved_elsewhere(&self) -> io::Result<bool> {
        if self.lock.get() >= Lock::Reserved {
            return Ok(false);
        }
        if unix_lock(&self.file, RESERVED_BYTE, 1, Fl::Write) {
            unix_lock(&self.file, RESERVED_BYTE, 1, Fl::Unlock);
            Ok(false)
        } else {
            Ok(true)
        }
    }

    #[cfg(windows)]
    fn reserved_elsewhere(&self) -> io::Result<bool> {
        if self.lock.get() >= Lock::Reserved {
            return Ok(false);
        }
        if win_lock(&self.file, RESERVED_BYTE, 1, true) {
            win_unlock(&self.file, RESERVED_BYTE, 1);
            Ok(false)
        } else {
            Ok(true)
        }
    }
}

#[cfg(any(windows, unix))]
impl Drop for FileStorage {
    fn drop(&mut self) {
        let _ = self.unlock(Lock::None);
    }
}

/// A database held in memory.
pub struct MemoryStorage {
    bytes: RefCell<Vec<u8>>,
}

impl MemoryStorage {
    pub fn new(bytes: Vec<u8>) -> MemoryStorage {
        MemoryStorage { bytes: RefCell::new(bytes) }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes.into_inner()
    }
}

impl Storage for MemoryStorage {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let bytes = self.bytes.borrow();
        let start = usize::try_from(offset).map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let end = start.checked_add(buf.len()).filter(|&e| e <= bytes.len());
        match end {
            Some(end) => {
                buf.copy_from_slice(&bytes[start..end]);
                Ok(())
            }
            None => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the bytes")),
        }
    }

    fn len(&self) -> io::Result<u64> {
        Ok(self.bytes.borrow().len() as u64)
    }

    fn write_at(&self, offset: u64, buf: &[u8]) -> io::Result<()> {
        let mut bytes = self.bytes.borrow_mut();
        let start = offset as usize;
        if bytes.len() < start + buf.len() {
            bytes.resize(start + buf.len(), 0);
        }
        bytes[start..start + buf.len()].copy_from_slice(buf);
        Ok(())
    }

    fn set_len(&self, len: u64) -> io::Result<()> {
        self.bytes.borrow_mut().resize(len as usize, 0);
        Ok(())
    }

    fn writable(&self) -> bool {
        true
    }
}
