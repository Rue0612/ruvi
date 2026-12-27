//! What a buffer's file held when it was last read or written, so a save
//! never replaces someone else's change without asking.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use sha2::{Digest as _, Sha256};

use crate::sandbox::{LastLink, open_plain};

/// Bytes read at a time while comparing a file.
const CHUNK_BYTES: usize = 64 * 1024;

/// The bytes a path held at one moment. The date is left out on purpose: a
/// file written again with the same text is no change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiskStamp {
    /// Not from a file, or only partly read: nothing to compare with.
    #[default]
    Unknown,
    /// There was no file.
    Absent,
    /// The file's length and SHA-256.
    Bytes { len: u64, sha256: [u8; 32] },
}

impl DiskStamp {
    /// The stamp of a file that holds `bytes`.
    #[must_use]
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self::Bytes {
            len: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }

    /// What `path` holds now. `Unknown` when it can't be read.
    #[must_use]
    pub fn read(path: &Path) -> Self {
        match fs::metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Self::Absent,
            Ok(_) => open_plain(path, LastLink::Follow)
                .and_then(|file| Self::hash(file).ok())
                .unwrap_or_default(),
            Err(_) => Self::Unknown,
        }
    }

    fn hash(mut file: File) -> std::io::Result<Self> {
        let mut hasher = Sha256::new();
        let mut chunk = vec![0; CHUNK_BYTES];
        let mut len = 0;
        loop {
            let read = file.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            len += read as u64;
            hasher.update(&chunk[..read]);
        }
        Ok(Self::Bytes {
            len,
            sha256: hasher.finalize().into(),
        })
    }

    /// Whether saving over `path` would drop something written there since
    /// this stamp was taken. A file that was deleted loses nothing.
    #[must_use]
    pub fn would_lose(self, path: &Path) -> bool {
        if self == Self::Unknown {
            return false;
        }
        match fs::metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            // The save itself reports why.
            Err(_) => false,
            Ok(meta) => match self {
                Self::Bytes { len, .. } if meta.len() == len => Self::read(path) != self,
                _ => true,
            },
        }
    }
}
