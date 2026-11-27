//! What the pages are read from and written to: a file, or bytes in memory (tests, fuzzing,
//! later the browser's OPFS). Locks between programs come with stage 4.

use std::cell::RefCell;
use std::io;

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
}

/// A file on disk.
#[cfg(any(windows, unix))]
pub struct FileStorage {
    file: std::fs::File,
    writable: bool,
}

#[cfg(any(windows, unix))]
impl FileStorage {
    pub fn open_read_only(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::File::open(path)?, writable: false })
    }

    pub fn open_read_write(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::OpenOptions::new().read(true).write(true).open(path)?, writable: true })
    }

    /// A new file (it must not exist yet).
    pub fn create_new(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(path)?, writable: true })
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
        Ok(self.file.metadata()?.len())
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
        self.file.sync_all()
    }

    fn writable(&self) -> bool {
        self.writable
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
