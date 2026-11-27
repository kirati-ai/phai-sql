//! What the pages are read from: a file, or bytes in memory (tests, fuzzing, later the browser's
//! OPFS). Locks and writing come with stages 3 and 4.

use std::io;

/// Bytes that can be read at any offset.
pub trait Storage {
    /// Fills `buf` from `offset`, or fails with `UnexpectedEof` past the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    fn len(&self) -> io::Result<u64>;
}

/// A file on disk, opened for reading only.
#[cfg(any(windows, unix))]
pub struct FileStorage {
    file: std::fs::File,
}

#[cfg(any(windows, unix))]
impl FileStorage {
    pub fn open_read_only(path: &std::path::Path) -> io::Result<FileStorage> {
        Ok(FileStorage { file: std::fs::File::open(path)? })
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
}

/// A database held in memory.
pub struct MemoryStorage {
    pub bytes: Vec<u8>,
}

impl Storage for MemoryStorage {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let start = usize::try_from(offset).map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let end = start.checked_add(buf.len()).filter(|&e| e <= self.bytes.len());
        match end {
            Some(end) => {
                buf.copy_from_slice(&self.bytes[start..end]);
                Ok(())
            }
            None => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the bytes")),
        }
    }

    fn len(&self) -> io::Result<u64> {
        Ok(self.bytes.len() as u64)
    }
}
