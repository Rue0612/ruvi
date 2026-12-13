//! Persistence helpers for undo history, crash recovery, and editor state (`T2.3`).

pub mod recovery;
pub mod state;
pub mod undofile;

use std::borrow::Cow;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use ropey::Rope;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;

pub use recovery::{
    RecoveryLiveness, RecoveryRecord, current_hostname, list_recovery_snapshots,
    read_recovery_snapshot, recovery_file_path, remove_recovery_snapshot, write_recovery_snapshot,
};
pub use state::{
    MAX_CMD_HISTORY, MAX_CURSOR_POSITIONS, MAX_MRU_FILES, MAX_SEARCH_HISTORY, PersistedCursorPos,
    PersistedGlobalMark, PersistentState,
};
pub use undofile::{UndoLoadResult, load_undo_file, save_undo_file, undo_file_path};

/// Errors produced by Ruvi's persistence subsystem.
#[derive(Debug, Error)]
pub enum PersistenceError {
    /// Underlying filesystem or OS I/O error.
    #[error("persistence I/O error: {0}")]
    Io(#[from] io::Error),
    /// Wire serialization error.
    #[error("serialization failed: {0}")]
    Serialize(String),
    /// Wire deserialization or structural validation error.
    #[error("deserialization failed: {0}")]
    Deserialize(String),
    /// LZ4 compression or decompression error.
    #[error("compression failed: {0}")]
    Compression(String),
    /// Persistence header is truncated or carries an unexpected magic tag.
    #[error("corrupt persistence header (expected magic {:?})", expected_magic)]
    CorruptHeader {
        /// Expected 8-byte file magic tag.
        expected_magic: &'static [u8; 8],
    },
    /// Persistence format version is unsupported by this build.
    #[error("unsupported persistence format version {0}")]
    UnsupportedVersion(u32),
    /// Uncompressed payload exceeds the configured safety limit.
    #[error("persistence payload too large ({size} bytes > {limit} limit)")]
    PayloadTooLarge {
        /// Reported or encoded payload size in bytes.
        size: usize,
        /// Maximum permitted payload size in bytes.
        limit: usize,
    },
}

/// Resolved filesystem locations for Ruvi's persisted state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistencePaths {
    /// Directory storing per-file `.undo` histories.
    pub undo_dir: PathBuf,
    /// Directory storing centralized `.swp` recovery snapshots.
    pub recovery_dir: PathBuf,
    /// Path to `state.bin` (MRU, histories, global marks, last cursors).
    pub state_file: PathBuf,
}

impl PersistencePaths {
    /// Derives persistence paths rooted under `data_dir` (e.g., `~/.local/share/ruvi`).
    #[must_use]
    pub fn from_data_dir(data_dir: &Path) -> Self {
        Self {
            undo_dir: data_dir.join("undo"),
            recovery_dir: data_dir.join("recovery"),
            state_file: data_dir.join("state.bin"),
        }
    }
}

/// Ensures `dir` (and any missing parents) exists with private `0o700` permissions on Unix.
pub fn ensure_secure_dir(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }

    #[cfg(unix)]
    {
        use std::fs::DirBuilder;
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)
    }
}

/// Atomically writes `bytes` to `path` via a same-directory temp file with `0o600` mode on Unix.
pub fn write_secure_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_secure_dir(parent)?;

    let mut temp = NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }

    temp.as_file_mut().write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Computes a stable lowercase SHA-256 hex digest identifying `path`.
///
/// Relative paths are resolved against [`std::env::current_dir`], the longest
/// existing ancestor is canonicalized, any remaining non-existent tail is
/// lexically normalized (`.` / `..` clamped at root/prefix), Windows verbatim
/// prefixes (`\\?\`, `\\?\UNC\`) are stripped, and the raw OS string bytes are
/// hashed so hashes match before and after a file is first written and remain
/// collision-free on non-UTF-8 paths.
#[must_use]
pub fn path_hash_hex(path: &Path) -> String {
    let normalized = normalize_persistence_path(path);
    let digest = Sha256::digest(normalized.as_os_str().as_encoded_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Normalizes `path` for deterministic persistence key generation across platforms.
#[must_use]
pub fn normalize_persistence_path(path: &Path) -> PathBuf {
    let resolved = if path.is_relative() {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    } else {
        path.to_path_buf()
    };

    let normalized = canonicalize_with_tail(&resolved);

    #[cfg(windows)]
    let normalized = strip_windows_verbatim(&normalized);

    normalized
}

fn canonicalize_with_tail(resolved: &Path) -> PathBuf {
    for ancestor in resolved.ancestors() {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        if let Ok(canon_ancestor) = fs::canonicalize(ancestor) {
            let tail = resolved.strip_prefix(ancestor).unwrap_or(Path::new(""));
            let mut out = canon_ancestor;
            for comp in tail.components() {
                match comp {
                    Component::Normal(seg) => out.push(seg),
                    Component::CurDir => {}
                    Component::ParentDir => {
                        if !matches!(
                            out.components().next_back(),
                            Some(Component::RootDir | Component::Prefix(_)) | None
                        ) {
                            out.pop();
                        }
                    }
                    Component::RootDir | Component::Prefix(_) => {}
                }
            }
            return out;
        }
    }

    lexical_normalize(resolved)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Strips Windows `\\?\` and `\\?\UNC\` verbatim path prefixes from a string path.
#[must_use]
pub fn strip_windows_verbatim_str(raw: &str) -> Cow<'_, str> {
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        Cow::Borrowed(stripped)
    } else {
        Cow::Borrowed(raw)
    }
}

#[cfg(windows)]
fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    PathBuf::from(strip_windows_verbatim_str(raw.as_ref()).as_ref())
}

/// Computes the SHA-256 digest of `rope` by streaming chunks without allocating a full `String`.
#[must_use]
pub fn rope_sha256(rope: &Rope) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for chunk in rope.chunks() {
        hasher.update(chunk.as_bytes());
    }
    hasher.finalize().into()
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "magics are statics")]
pub(crate) fn encode_framed<T: serde::Serialize>(
    magic: &'static [u8; 8],
    version: u32,
    max_uncompressed_bytes: usize,
    extra_header: &[u8],
    payload: &T,
) -> Result<Vec<u8>, PersistenceError> {
    let raw =
        postcard::to_allocvec(payload).map_err(|e| PersistenceError::Serialize(e.to_string()))?;
    if raw.len() > max_uncompressed_bytes {
        return Err(PersistenceError::PayloadTooLarge {
            size: raw.len(),
            limit: max_uncompressed_bytes,
        });
    }
    let uncompressed_len =
        u32::try_from(raw.len()).map_err(|_| PersistenceError::PayloadTooLarge {
            size: raw.len(),
            limit: max_uncompressed_bytes,
        })?;

    let compressed = lz4_flex::block::compress(&raw);
    let mut out = Vec::with_capacity(8 + 4 + extra_header.len() + 4 + compressed.len());
    out.extend_from_slice(magic);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(extra_header);
    out.extend_from_slice(&uncompressed_len.to_le_bytes());
    out.extend_from_slice(&compressed);
    Ok(out)
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the error keeps the static magic"
)]
pub(crate) fn decode_standard_framed<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    expected_magic: &'static [u8; 8],
    expected_version: u32,
    max_uncompressed_bytes: usize,
) -> Result<T, PersistenceError> {
    const HEADER_LEN: usize = 8 + 4 + 4;
    if bytes.len() < HEADER_LEN || &bytes[..8] != expected_magic {
        return Err(PersistenceError::CorruptHeader { expected_magic });
    }

    let version = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if version != expected_version {
        return Err(PersistenceError::UnsupportedVersion(version));
    }

    let uncompressed_len =
        u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    if uncompressed_len > max_uncompressed_bytes {
        return Err(PersistenceError::PayloadTooLarge {
            size: uncompressed_len,
            limit: max_uncompressed_bytes,
        });
    }

    decompress_and_deserialize(&bytes[HEADER_LEN..], uncompressed_len)
}

pub(crate) fn decompress_and_deserialize<T: serde::de::DeserializeOwned>(
    compressed: &[u8],
    uncompressed_len: usize,
) -> Result<T, PersistenceError> {
    let raw = lz4_flex::block::decompress(compressed, uncompressed_len)
        .map_err(|e| PersistenceError::Compression(e.to_string()))?;
    if raw.len() != uncompressed_len {
        return Err(PersistenceError::Compression(format!(
            "decompressed length mismatch: expected {uncompressed_len}, got {}",
            raw.len()
        )));
    }
    postcard::from_bytes(&raw).map_err(|e| PersistenceError::Deserialize(e.to_string()))
}
