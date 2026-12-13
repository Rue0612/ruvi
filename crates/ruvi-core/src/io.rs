//! Safe file loading, BOM/CRLF/UTF-8/binary/large-file guards, and atomic `tempfile` saves.

use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use ropey::Rope;
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::buffer::{Buffer, FileIdentity, LineEnding};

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
    /// Normal save refused because the buffer was loaded with lossy UTF-8 decoding.
    #[error("refusing to overwrite non-UTF-8 file without force: {}", .0.display())]
    EncodingLossy(PathBuf),
    /// Normal save refused because the buffer is marked read-only.
    #[error("buffer is read-only (use force to override): {}", .0.display())]
    ReadOnly(PathBuf),
    /// Underlying OS I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    /// Atomic temp-file persist error.
    #[error("atomic persist failed: {0}")]
    Persist(#[from] tempfile::PersistError),
    /// Normal save refused because the file on disk was replaced since it was loaded.
    #[error("file changed on disk since it was read (use force to overwrite): {}", .0.display())]
    ChangedOnDisk(PathBuf),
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

/// Loads a file from `path` with pre-read metadata, `[New]` file, BOM, CRLF,
/// lossy UTF-8, NUL/binary, and 10 MiB / 10 KiB safety guards.
pub fn load_file(path: &Path) -> Result<Buffer, IoError> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let mut buf = Buffer::new();
            buf.set_path(Some(path.to_path_buf()));
            buf.set_file_identity(None);
            buf.set_readonly(false);
            buf.mark_saved();
            return Ok(buf);
        }
        Err(e) => return Err(IoError::Io(e)),
    };

    if meta.is_dir() {
        return Err(IoError::IsDirectory(path.to_path_buf()));
    }

    let identity = identity_from_metadata(&meta);
    let pre_flagged_large = meta.len() > MAX_NORMAL_FILE_BYTES;

    let file = File::open(path)?;
    let cap = usize::try_from(meta.len().min(MAX_NORMAL_FILE_BYTES)).unwrap_or(usize::MAX);
    let mut raw = Vec::with_capacity(cap);
    // Cap read to MAX_NORMAL_FILE_BYTES (+1 to detect concurrent growth beyond 10 MiB)
    let limit = MAX_NORMAL_FILE_BYTES.saturating_add(1);
    file.take(limit).read_to_end(&mut raw)?;

    let exceeded_cap = raw.len() as u64 > MAX_NORMAL_FILE_BYTES;
    if exceeded_cap {
        raw.truncate(usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap_or(usize::MAX));
        let trimmed_len = trim_incomplete_trailing_utf8(&raw).len();
        raw.truncate(trimmed_len);
    }

    let mut buf = load_bytes_internal(&raw, pre_flagged_large || exceeded_cap);
    buf.set_path(Some(path.to_path_buf()));
    buf.set_file_identity(Some(identity));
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
        return load_bytes_internal(prefix, true);
    }
    load_bytes_internal(bytes, false)
}

fn load_bytes_internal(bytes: &[u8], pre_flagged_large: bool) -> Buffer {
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
    let readonly = encoding_lossy || large_file_guard || binary_guard;

    let mut buf = Buffer::from_rope(Rope::from_str(normalized.as_ref()));
    buf.set_has_bom(has_bom);
    buf.set_line_ending(line_ending);
    buf.set_encoding_lossy(encoding_lossy);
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

/// Creates the save temp file. On Unix it is requested with mode `0o666` so the
/// process umask decides the final mode of a newly created file, as with any
/// other editor; `tempfile`'s default `0o600` would leave new files private.
#[cfg(unix)]
fn new_temp_file(dir: &Path) -> io::Result<NamedTempFile> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o666))
        .tempfile_in(dir)
}

#[cfg(not(unix))]
fn new_temp_file(dir: &Path) -> io::Result<NamedTempFile> {
    NamedTempFile::new_in(dir)
}

/// Atomically writes `buffer` to `path` (or `buffer.path()` if `None`).
///
/// Resolves symlinks to target path, creates a temporary file in the target's
/// parent directory, preserves existing file permissions, writes optional BOM
/// and CRLF line endings, syncs to disk, persists atomically, and refreshes
/// `buffer.file_identity` from post-persist metadata.
///
/// Without `force`, refuses to overwrite the buffer's own file when it was
/// replaced on disk after it was loaded (its `(dev, ino)` identity changed).
pub fn save_file(
    buffer: &mut Buffer,
    path: Option<&Path>,
    force: bool,
) -> Result<PathBuf, IoError> {
    let target_arg = path
        .map(Path::to_path_buf)
        .or_else(|| buffer.path().cloned())
        .ok_or(IoError::NoFileName)?;

    if !force {
        if buffer.encoding_lossy() {
            return Err(IoError::EncodingLossy(target_arg));
        }
        if buffer.readonly() {
            return Err(IoError::ReadOnly(target_arg));
        }
    }

    let resolved_target = resolve_symlink_target(&target_arg)?;

    let is_own_file = path.is_none() || buffer.path().is_some_and(|p| p == &target_arg);
    if !force
        && is_own_file
        && let Some(loaded) = buffer.file_identity()
        && let Ok(meta) = fs::metadata(&resolved_target)
        && identity_from_metadata(&meta) != loaded
    {
        return Err(IoError::ChangedOnDisk(target_arg));
    }

    let parent_dir = match resolved_target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };

    let existing_perms = fs::metadata(&resolved_target).ok().map(|m| m.permissions());

    let temp = new_temp_file(parent_dir)?;
    if let Some(perms) = existing_perms {
        temp.as_file().set_permissions(perms)?;
    }

    {
        let mut writer = BufWriter::new(temp.as_file());
        if buffer.has_bom() {
            writer.write_all(&UTF8_BOM)?;
        }

        let use_crlf = buffer.line_ending() == LineEnding::CrLf;
        let mut prev_was_cr = false;

        for chunk in buffer.rope().chunks() {
            if use_crlf {
                for byte in chunk.as_bytes() {
                    if *byte == b'\n' && !prev_was_cr {
                        writer.write_all(b"\r\n")?;
                    } else {
                        writer.write_all(&[*byte])?;
                    }
                    prev_was_cr = *byte == b'\r';
                }
            } else {
                writer.write_all(chunk.as_bytes())?;
            }
        }
        writer.flush()?;
    }

    temp.as_file().sync_all()?;
    temp.persist(&resolved_target)?;

    let post_meta = fs::metadata(&resolved_target)?;
    buffer.set_file_identity(Some(identity_from_metadata(&post_meta)));
    if path.is_some() {
        buffer.set_path(Some(target_arg.clone()));
    }
    buffer.mark_saved();

    Ok(target_arg)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn new_file_and_directory_error() {
        let dir = tempdir().unwrap();

        // Directory returns IsDirectory
        assert!(matches!(
            load_file(dir.path()),
            Err(IoError::IsDirectory(_))
        ));

        // Nonexistent path returns empty [New] buffer bound to path
        let new_path = dir.path().join("fresh.txt");
        let buf = load_file(&new_path).unwrap();
        assert_eq!(buf.path().map(PathBuf::as_path), Some(new_path.as_path()));
        assert_eq!(buf.file_identity(), None);
        assert!(!buf.readonly());
        assert_eq!(buf.len_bytes(), 0);
        assert!(!buf.is_dirty());
    }

    #[test]
    fn bom_and_crlf_roundtrip_without_duplication() {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("win.txt");
        let original = b"\xEF\xBB\xBFline1\r\nline2\r\n";
        fs::write(&file_path, original).unwrap();

        let mut buf = load_file(&file_path).unwrap();
        assert!(buf.has_bom());
        assert_eq!(buf.line_ending(), LineEnding::CrLf);
        assert!(!buf.encoding_lossy());
        assert!(!buf.readonly());
        // Rope stores normalized LF without BOM
        assert_eq!(buf.rope().to_string(), "line1\nline2\n");

        save_file(&mut buf, None, false).unwrap();
        let saved = fs::read(&file_path).unwrap();
        assert_eq!(saved, original);
    }

    #[test]
    fn lossy_utf8_and_binary_guards_refuse_normal_save() {
        let dir = tempdir().unwrap();
        let bad_utf8 = dir.path().join("latin1.bin");
        fs::write(&bad_utf8, b"hello \xFF world").unwrap();

        let mut buf = load_file(&bad_utf8).unwrap();
        assert!(buf.encoding_lossy());
        assert!(buf.readonly());
        assert!(matches!(
            save_file(&mut buf, None, false),
            Err(IoError::EncodingLossy(_))
        ));

        // Force save succeeds
        save_file(&mut buf, None, true).unwrap();

        // NUL byte triggers binary_guard + readonly
        let bin_buf = load_bytes(b"abc\0def");
        assert!(bin_buf.binary_guard());
        assert!(bin_buf.readonly());
    }

    #[test]
    fn large_file_and_long_line_guards() {
        let dir = tempdir().unwrap();
        let long_line_path = dir.path().join("minified.js");
        let long_line = "x".repeat(MAX_NORMAL_LINE_BYTES + 10);
        fs::write(&long_line_path, &long_line).unwrap();

        let mut buf = load_file(&long_line_path).unwrap();
        assert!(buf.large_file_guard());
        assert!(buf.readonly());
        assert!(matches!(
            save_file(&mut buf, None, false),
            Err(IoError::ReadOnly(_))
        ));

        // > 10 MiB file guard
        let big_path = dir.path().join("big.txt");
        let big_bytes = vec![b'a'; usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap() + 64];
        fs::write(&big_path, &big_bytes).unwrap();
        let big_buf = load_file(&big_path).unwrap();
        assert!(big_buf.large_file_guard());
        assert!(big_buf.readonly());
        assert!(big_buf.len_bytes() <= usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_preserving_atomic_save_refreshes_inode_and_preserves_perms() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("real");
        fs::create_dir(&target_dir).unwrap();
        let target_path = target_dir.join("target.txt");
        fs::write(&target_path, "before\n").unwrap();
        fs::set_permissions(&target_path, fs::Permissions::from_mode(0o640)).unwrap();

        let link_path = dir.path().join("link.txt");
        symlink(&target_path, &link_path).unwrap();

        let mut buf = load_file(&link_path).unwrap();
        let old_id = buf.file_identity().unwrap();

        // Modify buffer
        let tx = crate::tx::Transaction::new(
            crate::tx::ChangeSet::single(
                crate::tx::Edit::new(
                    crate::coords::ByteIdx(0),
                    crate::coords::ByteIdx(6),
                    "after",
                ),
                buf.rope(),
            )
            .unwrap(),
            None,
            None,
            None,
            crate::tx::TxOrigin::User,
        );
        buf.commit(tx).unwrap();

        save_file(&mut buf, None, false).unwrap();

        // Symlink itself must remain a symlink!
        assert!(
            fs::symlink_metadata(&link_path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // Target file content updated and permissions preserved
        assert_eq!(fs::read_to_string(&target_path).unwrap(), "after\n");
        let perms = fs::metadata(&target_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(perms, 0o640);
        // Post-persist identity updated to new inode
        let post_id = file_identity(&target_path).unwrap();
        assert_eq!(buf.file_identity(), Some(post_id));
        assert_ne!(old_id.ino, 0);
    }

    #[test]
    fn trim_incomplete_trailing_utf8_handles_multibyte_boundaries_and_invalid_tails() {
        // Valid incomplete trailing sequences preceded by 4-byte emoji
        assert_eq!(
            trim_incomplete_trailing_utf8(b"\xF0\x9F\xA6\x80\xC3"),
            b"\xF0\x9F\xA6\x80"
        );
        assert_eq!(
            trim_incomplete_trailing_utf8(b"\xF0\x9F\xA6\x80\xE2\x82"),
            b"\xF0\x9F\xA6\x80"
        );
        assert_eq!(
            trim_incomplete_trailing_utf8(b"\xF0\x9F\xA6\x80\xF0\x9F\xA6"),
            b"\xF0\x9F\xA6\x80"
        );

        // Complete trailing multi-byte characters are preserved
        assert_eq!(
            trim_incomplete_trailing_utf8("🦀é".as_bytes()),
            "🦀é".as_bytes()
        );
        assert_eq!(
            trim_incomplete_trailing_utf8("🦀".as_bytes()),
            "🦀".as_bytes()
        );
        assert_eq!(trim_incomplete_trailing_utf8(b""), b"");

        // Genuinely invalid UTF-8 tails must NOT be swallowed
        assert_eq!(trim_incomplete_trailing_utf8(b"abc\x80"), b"abc\x80");
        assert_eq!(
            trim_incomplete_trailing_utf8(b"\x80\x80\x80"),
            b"\x80\x80\x80"
        );
        assert_eq!(
            trim_incomplete_trailing_utf8(b"\xC3\x80\x80"),
            b"\xC3\x80\x80"
        );
        assert_eq!(trim_incomplete_trailing_utf8(b"a\xF5\x80"), b"a\xF5\x80");
        assert_eq!(trim_incomplete_trailing_utf8(b"a\xE0\x80"), b"a\xE0\x80");
        assert_eq!(trim_incomplete_trailing_utf8(b"a\xED\xA0"), b"a\xED\xA0");
    }

    #[test]
    fn load_file_over_10mib_with_multibyte_chars_near_boundary_is_not_lossy() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("big_utf8.txt");
        let limit = usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap();
        let mut valid_utf8 = vec![b'a'; limit - 5];
        valid_utf8.extend_from_slice("🦀".as_bytes());
        valid_utf8.extend_from_slice("é".as_bytes());
        valid_utf8.extend_from_slice(b"\n");
        fs::write(&path, &valid_utf8).unwrap();

        let buf = load_file(&path).unwrap();
        assert!(buf.large_file_guard());
        assert!(buf.readonly());
        assert!(!buf.encoding_lossy());
    }
}
