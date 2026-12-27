//! Safe file loading, BOM/CRLF/UTF-8/binary/large-file guards, and atomic `tempfile` saves.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use ropey::Rope;
use thiserror::Error;

use crate::buffer::{Buffer, FileIdentity, LineEnding};
use crate::disk_stamp::DiskStamp;
use crate::no_links::{self, Folder};
use crate::sandbox::{real_path, through_process};

mod write;

pub(crate) use self::write::{mark_written, write_temp};

/// Maximum file byte size before `large_file_guard` + `readonly` activates (`10 MiB`).
pub const MAX_NORMAL_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Maximum single-line byte length before `large_file_guard` + `readonly` activates (`10 KiB`).
pub const MAX_NORMAL_LINE_BYTES: usize = 10 * 1024;

const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];
const MAX_SYMLINK_HOPS: usize = 40;

/// Errors produced during buffer loading or saving.
#[derive(Debug, Error)]
pub enum IoError {
    /// Target path is a directory, not a regular file.
    #[error("path is a directory: {}", .0.display())]
    IsDirectory(PathBuf),
    /// Buffer has no associated path for saving.
    #[error("no file name associated with buffer")]
    NoFileName,
    /// Save refused because the buffer was truncated on load; overwriting the
    /// source file would destroy data beyond the loaded prefix.
    #[error(
        "refusing to overwrite truncated file (write a copy with :w <path>): {}",
        .0.display()
    )]
    TruncatedBuffer(PathBuf),
    /// Normal save refused because the buffer was loaded with lossy UTF-8 decoding.
    #[error("refusing to overwrite non-UTF-8 file without force: {}", .0.display())]
    EncodingLossy(PathBuf),
    /// Normal save refused because the buffer is marked read-only.
    #[error("buffer is read-only (use force to override): {}", .0.display())]
    ReadOnly(PathBuf),
    /// A link leads the path to another file than when Ruvi opened or checked
    /// it: the path, and the other file.
    #[error("{} now leads to {} (:e! reads that file, :w! writes it)", .0.display(), .1.display())]
    Moved(PathBuf, PathBuf),
    /// Underlying OS I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    /// Atomic temp-file persist error.
    #[error("atomic persist failed: {0}")]
    Persist(#[source] io::Error),
    /// Save refused because the path goes through what a process has open.
    #[error("cannot save here, it leads to what a process has open (use the file's own path): {}", .0.display())]
    ThroughProcess(PathBuf),
    /// Normal save refused because the file on disk changed since it was read.
    #[error("file changed on disk since it was read (use force to overwrite): {}", .0.display())]
    ChangedOnDisk(PathBuf),
    /// Normal save refused because the other file it names already exists.
    #[error("E13: File exists (add ! to override)")]
    Exists(PathBuf),
    /// Save refused because another buffer has the file it names open.
    #[error("E139: File is loaded in another buffer")]
    OpenElsewhere(PathBuf),
}

/// Extracts `(st_dev, st_ino)` from file metadata on Unix platforms.
#[cfg(unix)]
#[must_use]
pub fn identity_from_metadata(meta: &fs::Metadata) -> FileIdentity {
    use std::os::unix::fs::MetadataExt;
    FileIdentity {
        dev: meta.dev(),
        ino: meta.ino(),
    }
}

/// Fallback file identity on non-Unix platforms.
#[cfg(not(unix))]
#[must_use]
pub fn identity_from_metadata(_meta: &fs::Metadata) -> FileIdentity {
    FileIdentity { dev: 0, ino: 0 }
}

/// Queries `fs::metadata(path)` and returns its [`FileIdentity`].
pub fn file_identity(path: &Path) -> io::Result<FileIdentity> {
    let meta = fs::metadata(path)?;
    Ok(identity_from_metadata(&meta))
}

/// Loads a file from `path`: `[New]` file, BOM, CRLF, lossy UTF-8, NUL/binary,
/// and 10 MiB / 10 KiB safety guards. A link that is put in the path meanwhile
/// is not followed.
pub fn load_file(path: &Path) -> Result<Buffer, IoError> {
    let real = real_path(path);
    if through_process(&real) {
        return load_by_name(&real, path);
    }
    // Looks without opening: a pipe's writer would notice.
    match no_links::find(&real) {
        Ok(Some((_, meta))) if !meta.is_file() && !meta.is_dir() => load_by_name(&real, path),
        _ => load_checked(&real, path),
    }
}

/// Loads what is no plain file on the disk, such as a pipe. `real` is its path
/// from [`real_path`], and `path` the one to show.
fn load_by_name(real: &Path, path: &Path) -> Result<Buffer, IoError> {
    let mut buf = match File::open(real) {
        Ok(file) => {
            let meta = file.metadata()?;
            if meta.is_dir() {
                return Err(IoError::IsDirectory(path.to_path_buf()));
            }
            if meta.is_file() && !through_process(real) {
                return Err(behind_link(real));
            }
            read_open(file, &meta, path)?
        }
        Err(e) if e.kind() == ErrorKind::NotFound => new_file(path),
        Err(e) => return Err(e.into()),
    };
    buf.set_real_path(real);
    Ok(buf)
}

/// Loads the file at `real`, a path that Ruvi already resolved, as
/// [`load_file`] does. What a link leads to is never read.
///
/// # Errors
/// [`IoError::Moved`] when a link is in the path now, and those of
/// [`load_file`].
pub fn load_real_file(real: &Path) -> Result<Buffer, IoError> {
    load_checked(real, real)
}

/// Loads the plain file at `real`. `path` is the one to show.
fn load_checked(real: &Path, path: &Path) -> Result<Buffer, IoError> {
    let mut buf = match no_links::open_file(real) {
        Ok(Some(file)) => {
            let meta = file.metadata()?;
            if meta.is_dir() {
                return Err(IoError::IsDirectory(path.to_path_buf()));
            }
            if !meta.is_file() {
                return Err(io::Error::new(ErrorKind::InvalidInput, "not a regular file").into());
            }
            read_open(file, &meta, path)?
        }
        Ok(None) => return Err(behind_link(real)),
        Err(e) if e.kind() == ErrorKind::NotFound => new_file(path),
        Err(e) if e.kind() == ErrorKind::IsADirectory || real.is_dir() => {
            return Err(IoError::IsDirectory(path.to_path_buf()));
        }
        Err(e) => return Err(e.into()),
    };
    buf.set_real_path(real);
    Ok(buf)
}

/// Why `path` can't be opened without following a link.
fn behind_link(path: &Path) -> IoError {
    if !no_links::has_links(path) {
        return io::Error::from(ErrorKind::NotADirectory).into();
    }
    let now = real_path(path);
    if now == path {
        return io::Error::other("too many levels of symbolic links").into();
    }
    IoError::Moved(path.to_path_buf(), now)
}

/// Whether `path` is written as a folder: it ends in `/` or `/.`.
fn names_folder(path: &Path) -> bool {
    let name = path.as_os_str().as_encoded_bytes();
    let name = name.strip_suffix(b".").unwrap_or(name);
    name.last()
        .is_some_and(|&last| std::path::is_separator(char::from(last)))
}

/// The empty buffer of a file that doesn't exist yet.
fn new_file(path: &Path) -> Buffer {
    let mut buf = Buffer::new();
    buf.set_path(Some(path.to_path_buf()));
    buf.set_file_identity(None);
    buf.set_disk_stamp(DiskStamp::Absent);
    buf.set_readonly(false);
    buf.mark_saved();
    buf
}

/// Reads the open `file`, which `path` names.
fn read_open(file: File, meta: &fs::Metadata, path: &Path) -> Result<Buffer, IoError> {
    let identity = identity_from_metadata(meta);
    let pre_flagged_large = meta.len() > MAX_NORMAL_FILE_BYTES;

    let cap = usize::try_from(meta.len().min(MAX_NORMAL_FILE_BYTES)).unwrap_or(usize::MAX);
    let mut raw = Vec::with_capacity(cap);
    // Cap read to MAX_NORMAL_FILE_BYTES (+1 to detect concurrent growth beyond 10 MiB)
    let limit = MAX_NORMAL_FILE_BYTES.saturating_add(1);
    file.take(limit).read_to_end(&mut raw)?;

    let exceeded_cap = raw.len() as u64 > MAX_NORMAL_FILE_BYTES;
    // A file only partly read can't be saved over, so it needs no stamp.
    let stamp = if exceeded_cap {
        DiskStamp::Unknown
    } else {
        DiskStamp::of_bytes(&raw)
    };
    if exceeded_cap {
        raw.truncate(usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap_or(usize::MAX));
        let trimmed_len = trim_incomplete_trailing_utf8(&raw).len();
        raw.truncate(trimmed_len);
    }

    let mut buf = load_bytes_internal(&raw, pre_flagged_large || exceeded_cap, exceeded_cap);
    buf.set_path(Some(path.to_path_buf()));
    buf.set_file_identity(Some(identity));
    buf.set_disk_stamp(stamp);
    buf.mark_saved();
    Ok(buf)
}

/// Loads raw bytes (for example from piped `stdin`) through the same BOM, CRLF,
/// lossy UTF-8, NUL/binary, and large-file/long-line guards as [`load_file`].
#[must_use]
pub fn load_bytes(bytes: &[u8]) -> Buffer {
    let oversized = bytes.len() as u64 > MAX_NORMAL_FILE_BYTES;
    if oversized {
        let prefix = trim_incomplete_trailing_utf8(
            &bytes[..usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap_or(usize::MAX)],
        );
        return load_bytes_internal(prefix, true, true);
    }
    load_bytes_internal(bytes, false, false)
}

fn load_bytes_internal(bytes: &[u8], pre_flagged_large: bool, truncated: bool) -> Buffer {
    let (has_bom, payload) = if bytes.starts_with(&UTF8_BOM) {
        (true, &bytes[UTF8_BOM.len()..])
    } else {
        (false, bytes)
    };

    let has_nul = payload.contains(&0);

    let (decoded, encoding_lossy) = match std::str::from_utf8(payload) {
        Ok(s) => (std::borrow::Cow::Borrowed(s), false),
        Err(_) => (String::from_utf8_lossy(payload), true),
    };

    // Only treat the file as CRLF when every line break is CRLF. Normalising a
    // file with mixed endings would rewrite its bare LF lines on save.
    let crlf_count = decoded.matches("\r\n").count();
    let has_crlf = crlf_count > 0 && crlf_count == decoded.matches('\n').count();
    let line_ending = if has_crlf {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };

    let normalized: std::borrow::Cow<'_, str> = if has_crlf {
        std::borrow::Cow::Owned(decoded.replace("\r\n", "\n"))
    } else {
        decoded
    };

    let has_long_line = normalized
        .split('\n')
        .any(|line| line.len() > MAX_NORMAL_LINE_BYTES);

    let large_file_guard = pre_flagged_large || has_long_line;
    let binary_guard = has_nul;
    let readonly = encoding_lossy || large_file_guard || binary_guard || truncated;

    let mut buf = Buffer::from_rope(Rope::from_str(normalized.as_ref()));
    buf.set_has_bom(has_bom);
    buf.set_line_ending(line_ending);
    buf.set_encoding_lossy(encoding_lossy);
    buf.set_truncated(truncated);
    buf.set_large_file_guard(large_file_guard);
    buf.set_binary_guard(binary_guard);
    buf.set_readonly(readonly);
    buf.mark_saved();
    buf
}

/// Trims up to 3 trailing incomplete UTF-8 sequence bytes when a valid UTF-8
/// stream was truncated at `MAX_NORMAL_FILE_BYTES`, without swallowing
/// genuinely invalid UTF-8 sequences.
fn trim_incomplete_trailing_utf8(bytes: &[u8]) -> &[u8] {
    let mut idx = bytes.len();
    let min_idx = bytes.len().saturating_sub(3);
    while idx > min_idx && (bytes[idx - 1] & 0xC0) == 0x80 {
        idx -= 1;
    }

    if idx == 0 {
        return bytes;
    }

    let lead_idx = idx - 1;
    let expected_len = match bytes[lead_idx] {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return bytes,
    };

    if expected_len > bytes.len() - lead_idx
        && matches!(std::str::from_utf8(&bytes[lead_idx..]), Err(err) if err.error_len().is_none())
    {
        &bytes[..lead_idx]
    } else {
        bytes
    }
}

/// Resolves symlinks on `path` so atomic save writes through to the real target
/// path without replacing the symlink itself.
fn resolve_symlink_target(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..MAX_SYMLINK_HOPS {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = fs::read_link(&current)?;
                current = if target.is_relative() {
                    match current.parent() {
                        Some(parent) if !parent.as_os_str().is_empty() => parent.join(target),
                        _ => target,
                    }
                } else {
                    target
                };
            }
            Ok(_) => return Ok(current),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(current),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        ErrorKind::InvalidInput,
        "too many levels of symbolic links",
    ))
}

/// Returns `true` when `target_arg` / `resolved_target` refers to the buffer's
/// own backing file (including via symlinks, canonical paths, or Unix `(dev, ino)`).
fn targets_own_file(
    buffer: &Buffer,
    path: Option<&Path>,
    target_arg: &Path,
    resolved_target: &Path,
) -> bool {
    if path.is_none() {
        return true;
    }
    if let Some(buf_path) = buffer.path() {
        if buf_path == target_arg {
            return true;
        }
        if let Ok(resolved_buf) = resolve_symlink_target(buf_path)
            && resolved_buf == resolved_target
        {
            return true;
        }
        if let (Ok(canon_buf), Ok(canon_target)) = (
            fs::canonicalize(buf_path),
            fs::canonicalize(resolved_target),
        ) && canon_buf == canon_target
        {
            return true;
        }
    }
    if cfg!(unix)
        && let Some(loaded) = buffer.file_identity()
        && let Ok(meta) = fs::metadata(resolved_target)
        && identity_from_metadata(&meta) == loaded
    {
        return true;
    }
    false
}

/// Whether writing to `path` writes the file `buffer` has open, under this or
/// another name of it.
pub(crate) fn is_own_file(buffer: &Buffer, path: &Path) -> bool {
    resolve_symlink_target(path)
        .is_ok_and(|resolved| targets_own_file(buffer, Some(path), path, &resolved))
}

/// Atomically writes `buffer` to `path` (or `buffer.path()` if `None`) and
/// returns the path written.
///
/// Resolves symlinks to target path, creates a temporary file in the target's
/// parent directory, preserves existing file permissions, writes optional BOM
/// and CRLF line endings, syncs to disk and persists atomically.
///
/// As in Neovim, writing to another file leaves a copy there: the buffer keeps
/// its name and stays modified. A buffer without a name takes `path`. Writing
/// the buffer's own file, under any of its names, writes `buffer.path()` and
/// marks it saved.
///
/// Refuses to overwrite a truncated buffer's own file even when `force` is
/// `true`.
///
/// Without `force`, refuses to overwrite the buffer's own file when its bytes
/// are not the ones last read or written there ([`DiskStamp`]), and to replace
/// any other file that exists.
pub fn save_file(
    buffer: &mut Buffer,
    path: Option<&Path>,
    force: bool,
) -> Result<PathBuf, IoError> {
    let own = buffer.path().cloned();
    let other = path.filter(|&path| !is_own_file(buffer, path));
    let is_own_file = other.is_none();
    let target_arg = other
        .map(Path::to_path_buf)
        .or_else(|| own.clone())
        .ok_or(IoError::NoFileName)?;

    if buffer.truncated() && is_own_file {
        return Err(IoError::TruncatedBuffer(target_arg));
    }

    if names_folder(&target_arg) {
        return Err(IoError::IsDirectory(target_arg));
    }
    if !force && is_own_file && buffer.encoding_lossy() {
        return Err(IoError::EncodingLossy(target_arg));
    }
    if !force && is_own_file && buffer.readonly() {
        return Err(IoError::ReadOnly(target_arg));
    }

    let same = if own.is_some() && is_own_file && !force {
        buffer
            .same_real_path()
            .map(|real| real.map(Path::to_path_buf))?
    } else {
        None
    };
    let real = same.unwrap_or_else(|| real_path(&target_arg));
    if through_process(&real) {
        return Err(IoError::ThroughProcess(target_arg));
    }
    let (Some(folder), Some(name)) = (real.parent(), real.file_name()) else {
        return Err(IoError::IsDirectory(target_arg));
    };
    // From here on by the open folder, whatever its path leads to by now.
    let folder = Folder::open(folder)?.ok_or_else(|| behind_link(&real))?;
    let target = folder.join(name);
    // Links were followed, so this one came later or leads to itself.
    if target.is_symlink() {
        return Err(behind_link(&real));
    }

    // A directory is left to fail on its own when the save replaces it.
    let exists = target.exists() || target_arg.is_symlink();
    if !force && !is_own_file && exists && !target.is_dir() {
        return Err(IoError::Exists(target_arg));
    }

    if !force && is_own_file && buffer.disk_stamp().would_lose(&target) {
        return Err(IoError::ChangedOnDisk(target_arg));
    }

    let (temp, stamp) = write_temp(buffer, &target)?;
    // Dropping the error removes the temporary file while the folder is open.
    let file = temp
        .persist(&target)
        .map_err(|err| IoError::Persist(err.error))?;
    if own.is_some() && !is_own_file {
        return Ok(target_arg);
    }
    mark_written(buffer, &file, stamp)?;
    if own.is_none() {
        buffer.set_path(Some(target_arg.clone()));
        // Text cut short on load (from a pipe) is whole in its new file.
        if buffer.truncated() {
            buffer.set_truncated(false);
            if !buffer.binary_guard() && !buffer.encoding_lossy() {
                buffer.set_readonly(false);
            }
        }
    }
    buffer.set_real_path(&real);
    Ok(target_arg)
}

#[cfg(test)]
mod tests;
