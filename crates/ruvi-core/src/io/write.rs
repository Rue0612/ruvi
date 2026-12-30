//! The two halves of a save: a synced temporary file beside the target, and
//! what the buffer remembers once it is in place.

use std::fs;
use std::io::{self, BufWriter, Read, Seek, Write};
use std::path::Path;

use tempfile::NamedTempFile;

use super::{IoError, UTF8_BOM, identity_from_metadata};
use crate::buffer::{Buffer, LineEnding};
use crate::disk_stamp::DiskStamp;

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

/// Writes `buffer`, synced, to a temporary file beside `target` with the
/// permissions `target` has.
pub(crate) fn write_temp(
    buffer: &Buffer,
    target: &Path,
) -> Result<(NamedTempFile, DiskStamp), IoError> {
    let parent_dir = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };

    let existing_perms = fs::metadata(target).ok().map(|m| m.permissions());

    // Without the name of the temporary file, which tells the user nothing.
    let temp = new_temp_file(parent_dir).map_err(|err| io::Error::from(err.kind()))?;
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
        if buffer.lacks_last_break() {
            writer.write_all(if use_crlf { b"\r\n" } else { b"\n" })?;
        }
        writer.flush()?;
    }

    temp.as_file().sync_all()?;
    let stamp = stamp_of(temp.as_file())?;
    Ok((temp, stamp))
}

/// The stamp of everything written to `file`.
fn stamp_of(mut file: &fs::File) -> io::Result<DiskStamp> {
    let mut bytes = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    Ok(DiskStamp::of_bytes(&bytes))
}

/// Marks `buffer` as saved to the open `file`, which holds `stamp`.
pub(crate) fn mark_written(
    buffer: &mut Buffer,
    file: &fs::File,
    stamp: DiskStamp,
) -> io::Result<()> {
    buffer.set_file_identity(identity_from_metadata(&file.metadata()?));
    buffer.set_disk_stamp(stamp);
    buffer.mark_saved();
    Ok(())
}
