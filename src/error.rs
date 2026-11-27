use std::fmt;

/// What went wrong. Every way a file can be wrong is an error, never a panic.
#[derive(Debug)]
pub enum Error {
    /// The operating system's error reading the file.
    Io(std::io::Error),
    /// Not a SQLite 3 file at all.
    NotADatabase(String),
    /// A SQLite file whose bytes contradict the file format: damaged, cut short, or not written by
    /// a correct program.
    Corrupt(String),
    /// A correct file that uses something this stage can't read yet. Refused rather than misread.
    Unsupported(String),
    /// No table or index of that name.
    NoSuchTable(String),
    /// Another program held a lock for longer than the busy timeout ("database is locked").
    Busy(String),
    /// A statement that is wrong: a syntax error, an unknown column or function, a misused
    /// aggregate. The text is worded as SQLite words it.
    Sql(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NotADatabase(why) => write!(f, "not a SQLite database: {why}"),
            Error::Corrupt(why) => write!(f, "the database is damaged: {why}"),
            Error::Unsupported(why) => write!(f, "not supported yet: {why}"),
            Error::NoSuchTable(name) => write!(f, "no table or index named {name}"),
            Error::Sql(why) => write!(f, "{why}"),
            Error::Busy(why) => write!(f, "database is locked: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

pub(crate) fn corrupt(why: impl Into<String>) -> Error {
    Error::Corrupt(why.into())
}
