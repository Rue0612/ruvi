//! Persistence helpers for undo history, crash recovery, and editor state (`T2.3`).

pub mod breakpoints;
pub mod history;
mod limits;
pub mod recovery;
pub mod state;
pub mod undofile;

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ropey::Rope;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;

#[cfg(windows)]
use crate::path_util::strip_windows_verbatim;
use crate::path_util::{lexical_normalize, resolve_against_cwd};

pub use crate::path_util::strip_windows_verbatim_str;

use limits::Limits;

pub use breakpoints::{BREAKPOINTS_EXTENSION, load_breakpoints, save_breakpoints};
pub use history::{Keep, Stored, UNDO_EXTENSION, prune_files};
pub use recovery::{
    RecoveryLiveness, RecoveryRecord, RopeText, current_hostname, new_recovery_path,
    read_recovery_record, recovery_copies_of, remove_recovery_copy, unix_now_secs,
    write_recovery_record,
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
    /// Path to `history.bin` (when each entry of `state.bin` was last used).
    pub ages_file: PathBuf,
    /// Directory storing the breakpoints of each project.
    pub breakpoints_dir: PathBuf,
}

impl PersistencePaths {
    /// Derives persistence paths rooted under `data_dir` (e.g., `~/.local/share/ruvi`).
    #[must_use]
    pub fn from_data_dir(data_dir: &Path) -> Self {
        Self {
            undo_dir: data_dir.join("undo"),
            recovery_dir: data_dir.join("recovery"),
            state_file: data_dir.join("state.bin"),
            ages_file: data_dir.join("history.bin"),
            breakpoints_dir: data_dir.join("breakpoints"),
        }
    }
}

/// Creates `dir` and any missing parents for the user alone (`0o700`), whatever
/// the umask: with `002`, the default of some systems, others could write in
/// them. One that is there stays as it is.
///
/// # Errors
/// When one can't be created.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut make = fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(dir)
}

/// Ensures `dir` (and any missing parents) exists with private `0o700` permissions on Unix.
pub fn ensure_secure_dir(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }

    create_private_dir(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Atomically writes `bytes` to `path` via a same-directory temp file with `0o600` mode on Unix.
/// The folder of `path` becomes private (`0o700`); for a folder that is Ruvi's own data.
pub fn write_secure_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    ensure_secure_dir(parent_of(path))?;
    replace_private(path, bytes, Sync::ToDisk)
}

/// Like [`write_secure_atomic`], but a folder that is there keeps its
/// permissions: it may be the user's, such as a link into their dotfiles. A
/// `path` that is a link stays one, and the file it leads to is replaced.
///
/// # Errors
/// When the folder or the file can't be written, or `path` is a link to what
/// is not a file of the user's.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_private_dir(parent_of(path))?;
    replace_private(&linked_file(path)?, bytes, Sync::ToDisk)
}

/// Like [`write_private_atomic`], for a file that a crash may lose, such as the
/// key of a running process. It doesn't wait for the disk, which can take
/// seconds while a large file written just before is still on its way there.
///
/// # Errors
/// When the folder or the file can't be written.
pub fn write_private_transient(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_private_dir(parent_of(path))?;
    replace_private(path, bytes, Sync::Later)
}

/// Whether a write waits until the disk has the file.
#[derive(Clone, Copy, PartialEq)]
enum Sync {
    ToDisk,
    Later,
}

fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// The file that writing to `path` reaches: `path` itself, or what the links
/// there lead to. Through a link, only a regular file of the user's is
/// written, or a new one in a folder of theirs.
fn linked_file(path: &Path) -> io::Result<PathBuf> {
    /// As many as Linux follows in one path.
    const MOST_LINKS: usize = 40;

    let mut file = path.to_path_buf();
    for _ in 0..=MOST_LINKS {
        match fs::symlink_metadata(&file) {
            Ok(found) if found.is_symlink() => {
                file = parent_of(&file).join(fs::read_link(&file)?);
                continue;
            }
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ if file == path => {}
            Ok(found) => ensure_users(&found, found.is_file(), path)?,
            Err(_) => ensure_users(&fs::metadata(parent_of(&file))?, true, path)?,
        }
        return Ok(file);
    }
    Err(io::Error::other("too many links"))
}

/// Refuses what the link at `path` leads to unless it `fits` and is the user's.
fn ensure_users(found: &fs::Metadata, fits: bool, path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let fits = {
        use std::os::unix::fs::MetadataExt as _;
        // A file that was just made says who the user is.
        fits && found.uid() == tempfile::tempfile_in(parent_of(path))?.metadata()?.uid()
    };
    if fits {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the link does not lead to a file of yours",
    ))
}

fn replace_private(path: &Path, bytes: &[u8], sync: Sync) -> io::Result<()> {
    let mut temp = NamedTempFile::new_in(parent_of(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }

    temp.as_file_mut().write_all(bytes)?;
    if sync == Sync::ToDisk {
        temp.as_file().sync_all()?;
    }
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
    let resolved = resolve_against_cwd(path);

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
            return lexical_normalize(&canon_ancestor.join(tail));
        }
    }

    lexical_normalize(resolved)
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
    // Sized first, so the buffer is allocated once instead of growing by copies.
    let serialize_error = |e: postcard::Error| PersistenceError::Serialize(e.to_string());
    let size = postcard::experimental::serialized_size(payload).map_err(serialize_error)?;
    if size > max_uncompressed_bytes {
        return Err(PersistenceError::PayloadTooLarge {
            size,
            limit: max_uncompressed_bytes,
        });
    }
    let raw = postcard::to_extend(payload, Vec::with_capacity(size)).map_err(serialize_error)?;
    let uncompressed_len =
        u32::try_from(raw.len()).map_err(|_| PersistenceError::PayloadTooLarge {
            size: raw.len(),
            limit: max_uncompressed_bytes,
        })?;

    let header = 8 + 4 + extra_header.len() + 4;
    let bound = header + lz4_flex::block::get_maximum_output_size(raw.len());
    let mut out = Vec::with_capacity(bound);
    out.extend_from_slice(magic);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(extra_header);
    out.extend_from_slice(&uncompressed_len.to_le_bytes());
    // Compressed in place, so there is no second copy of the compressed bytes.
    out.resize(bound, 0);
    let written = lz4_flex::block::compress_into(&raw, &mut out[header..])
        .map_err(|e| PersistenceError::Compression(e.to_string()))?;
    out.truncate(header + written);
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
    limits: Limits,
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
    if uncompressed_len > limits.payload {
        return Err(PersistenceError::PayloadTooLarge {
            size: uncompressed_len,
            limit: limits.payload,
        });
    }

    decompress_and_deserialize(&bytes[HEADER_LEN..], uncompressed_len, limits)
}

pub(crate) fn decompress_and_deserialize<T: serde::de::DeserializeOwned>(
    compressed: &[u8],
    uncompressed_len: usize,
    limits: Limits,
) -> Result<T, PersistenceError> {
    let raw = lz4_flex::block::decompress(compressed, uncompressed_len)
        .map_err(|e| PersistenceError::Compression(e.to_string()))?;
    if raw.len() != uncompressed_len {
        return Err(PersistenceError::Compression(format!(
            "decompressed length mismatch: expected {uncompressed_len}, got {}",
            raw.len()
        )));
    }
    limits::from_bytes(&raw, limits.structure)
        .map_err(|e| PersistenceError::Deserialize(e.to_string()))
}
