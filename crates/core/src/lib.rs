//! sshsync core logic, shared by the CLI and the GUI.

mod fsx;
pub mod key;
pub mod location;
pub mod paths;
pub mod topology;
pub mod update;

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("ssh key error: {0}")]
    Key(#[from] ssh_key::Error),
    #[error("invalid key name: {0:?}")]
    InvalidName(String),
    #[error("key {0:?} already exists")]
    AlreadyExists(String),
    #[error("key {0:?} not found")]
    NotFound(String),
    #[error("cannot determine the home directory")]
    NoHome,
    #[error("topology file {path} is corrupt: {msg}")]
    Store { path: PathBuf, msg: String },
    #[error("invalid topology: {0}")]
    Invalid(String),
    #[error("update: {0}")]
    Update(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) trait IoContext<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::Io {
            path: path.into(),
            source,
        })
    }
}
