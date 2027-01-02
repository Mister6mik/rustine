//! Les erreurs de fichier, avec les numéros que la puce attend.

use std::io;

use nix::errno::Errno;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Failure {
    Parameter = -2,
    BadName = -3,
    TooManyFiles = -5,
    NoMoreFiles = -6,
    NotFound = -9,
    BadHandle = -10,
    Unsupported = -12,
    Denied = -16,
    General = -18,
    NoFolder = -19,
    Full = -22,
    Exists = -36,
    TooLong = -49,
}

impl Failure {
    pub fn code(self) -> i32 {
        self as i32
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error().map(Errno::from_raw) {
            Some(Errno::EMFILE) => Self::TooManyFiles,
            Some(Errno::EACCES | Errno::EPERM | Errno::EROFS | Errno::ELOOP) => Self::Denied,
            Some(Errno::ENOENT) => Self::NotFound,
            Some(Errno::EEXIST) => Self::Exists,
            Some(Errno::ENOSPC) => Self::Full,
            Some(Errno::ENOTDIR) => Self::NoFolder,
            _ => Self::General,
        }
    }
}
