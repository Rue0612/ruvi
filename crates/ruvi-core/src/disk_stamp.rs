//! What a buffer's file held when it was last read or written, so a save
//! never replaces someone else's change without asking.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use sha2::{Digest as _, Sha256};

use crate::sandbox::{LastLink, open_plain};

/// Bytes read at a time while comparing a file.
const CHUNK_BYTES: usize = 64 * 1024;
/// The most of a file of any length that is read for its stamp.
const MAX_READ_BYTES: u64 = 256 * 1024 * 1024;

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

    /// What `path` holds now. `Unknown` when it can't be read, or is far
    /// larger than what Ruvi edits.
    #[must_use]
    pub fn read(path: &Path) -> Self {
        match fs::metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Self::Absent,
            Ok(_) => open_plain(path, LastLink::Follow)
                .ok()
                .and_then(|file| Self::hash(file, MAX_READ_BYTES).ok())
                .unwrap_or_default(),
            Err(_) => Self::Unknown,
        }
    }

    fn hash(file: File, most: u64) -> std::io::Result<Self> {
        if file.metadata()?.len() > most {
            return Err(ErrorKind::FileTooLarge.into());
        }
        let mut hasher = Sha256::new();
        let mut chunk = vec![0; CHUNK_BYTES];
        let mut len = 0;
        // A file can have terabytes that take no place on the disk, and some
        // of the system's say that they are empty and have no end.
        let mut file = file.take(most.saturating_add(1));
        loop {
            let read = file.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            len += read as u64;
            hasher.update(&chunk[..read]);
        }
        if len > most {
            return Err(ErrorKind::FileTooLarge.into());
        }
        Ok(Self::Bytes {
            len,
            sha256: hasher.finalize().into(),
        })
    }

    /// Whether `path` still holds these bytes.
    #[must_use]
    pub fn is_at(self, path: &Path) -> bool {
        let Self::Bytes { len, .. } = self else {
            return false;
        };
        let open = open_plain(path, LastLink::Follow);
        let same_len = |file: &File| file.metadata().is_ok_and(|meta| meta.len() == len);
        open.ok()
            .filter(same_len)
            .is_some_and(|file| Self::hash(file, len).is_ok_and(|now| now == self))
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
            Ok(_) => !self.is_at(path),
        }
    }
}
