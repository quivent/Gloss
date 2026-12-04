//! Errors, with the protocol codes of SPECIFICATION §6.1.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    NotFound,
    Version,
    Symlink,
    TooLarge,
    NotUtf8Path,
    Protocol(String),
    BadAnchor,
    NoTask,
    UnknownMethod(String),
    Internal(String),
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn code(&self) -> i64 {
        match self {
            Error::NotFound => -32001,
            Error::Version => -32002,
            Error::Symlink => -32003,
            Error::TooLarge => -32004,
            Error::NotUtf8Path => -32005,
            Error::Protocol(_) | Error::BadAnchor | Error::NoTask => -32006,
            Error::UnknownMethod(_) => -32601,
            Error::Internal(_) => -32603,
            Error::Io(_) => -32000,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Error::NotFound => "E_NOT_FOUND",
            Error::Version => "E_VERSION",
            Error::Symlink => "E_SYMLINK",
            Error::TooLarge => "E_TOO_LARGE",
            Error::NotUtf8Path => "E_NOT_UTF8_PATH",
            Error::Protocol(_) => "E_PROTOCOL",
            Error::BadAnchor => "E_PROTOCOL",
            Error::NoTask => "E_PROTOCOL",
            Error::UnknownMethod(_) => "E_METHOD",
            Error::Internal(_) => "E_INTERNAL",
            Error::Io(_) => "E_IO",
        }
    }
    /// Maps an error opening a file.
    pub fn from_open(e: std::io::Error) -> Error {
        match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound,
            _ if e.to_string().contains("E_TOO_LARGE") => Error::TooLarge,
            _ => Error::Io(e),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Protocol(m) => write!(f, "E_PROTOCOL: {m}"),
            Error::BadAnchor => write!(f, "E_PROTOCOL: unknown anchor"),
            Error::NoTask => write!(f, "E_PROTOCOL: no such task"),
            Error::Io(e) => write!(f, "E_IO: {e}"),
            Error::UnknownMethod(m) => write!(f, "E_METHOD: unknown method {m}"),
            Error::Internal(m) => write!(f, "E_INTERNAL: internal error, the request was dropped ({m})"),
            Error::NotFound => write!(f, "E_NOT_FOUND: no such file"),
            Error::Version => write!(f, "E_VERSION: the document changed; refresh and retry"),
            Error::Symlink => write!(f, "E_SYMLINK: refusing to write through a symbolic link"),
            Error::TooLarge => write!(f, "E_TOO_LARGE: documents over 4 GiB are not supported"),
            Error::NotUtf8Path => write!(f, "E_NOT_UTF8_PATH: path is not UTF-8"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::NotFound
        } else {
            Error::Io(e)
        }
    }
}
