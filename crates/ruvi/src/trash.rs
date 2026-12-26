//! Safe, zero-dependency OS trash deletion.
//!
//! Replaces the archived `trash` crate (17 transitive crates):
//! - Linux / other Unix: Freedesktop Trash 1.0 (`$XDG_DATA_HOME/Trash` or
//!   `$HOME/.local/share/Trash`) with atomic `.trashinfo` creation and
//!   cross-device copy+remove fallback.
//! - macOS: moves entries into `$HOME/.Trash` with collision-free naming.
//! - Windows: delegates to PowerShell `Microsoft.VisualBasic.FileIO.FileSystem`
//!   with `SendToRecycleBin`.

use std::path::Path;

/// Moves `path` to the OS trash/recycle bin.
pub(crate) fn delete(path: &Path) -> Result<(), String> {
    if path.symlink_metadata().is_err() {
        return Err(format!("path does not exist: {}", path.display()));
    }
    delete_impl(path)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn delete_impl(path: &Path) -> Result<(), String> {
    use std::fs::{self, DirBuilder, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    let abs = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let base_name = abs
        .file_name()
        .ok_or_else(|| format!("cannot trash path without file name: {}", abs.display()))?;
    let trash_root = xdg_trash_dir()?;
    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    for dir in [&trash_root, &files_dir, &info_dir] {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| e.to_string())?;
    }

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let info_body = format_trashinfo(&abs, now_secs);

    let name_str = base_name.to_string_lossy();
    let (dest, info_path, mut info_file) = {
        let mut attempt = 0u32;
        loop {
            let candidate = collision_name(&name_str, attempt);
            let info_path = info_dir.join(format!("{candidate}.trashinfo"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&info_path)
            {
                Ok(file) => break (files_dir.join(&candidate), info_path, file),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    attempt = attempt
                        .checked_add(1)
                        .ok_or_else(|| "too many trash name collisions".to_owned())?;
                }
                Err(err) => return Err(err.to_string()),
            }
        }
    };

    if let Err(err) = info_file.write_all(info_body.as_bytes()) {
        let _ = fs::remove_file(&info_path);
        return Err(err.to_string());
    }
    drop(info_file);

    if let Err(err) = move_entry(path, &dest) {
        let _ = fs::remove_file(&info_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn delete_impl(path: &Path) -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or_else(|| "HOME is not set".to_owned())?;
    let trash_dir = std::path::PathBuf::from(home).join(".Trash");
    std::fs::create_dir_all(&trash_dir).map_err(|e| e.to_string())?;
    let base_name = path
        .file_name()
        .ok_or_else(|| format!("cannot trash path without file name: {}", path.display()))?;
    let name_str = base_name.to_string_lossy();
    let mut attempt = 0u32;
    let dest = loop {
        let candidate = trash_dir.join(collision_name(&name_str, attempt));
        if !candidate.exists() {
            break candidate;
        }
        attempt = attempt
            .checked_add(1)
            .ok_or_else(|| "too many trash name collisions".to_owned())?;
    };
    move_entry(path, &dest)
}

#[cfg(windows)]
fn delete_impl(path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    let escaped = path.to_string_lossy().replace('\'', "''");
    let method = if meta.is_dir() {
        "DeleteDirectory"
    } else {
        "DeleteFile"
    };
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         [Microsoft.VisualBasic.FileIO.FileSystem]::{method}(\
         '{escaped}', 'OnlyErrorDialogs', 'SendToRecycleBin')"
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("recycle bin command failed with status {status}"))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn xdg_trash_dir() -> Result<std::path::PathBuf, String> {
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(std::path::PathBuf::from(data_home).join("Trash"));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| "HOME is not set".to_owned())?;
    Ok(std::path::PathBuf::from(home).join(".local/share/Trash"))
}

#[cfg(unix)]
fn move_entry(src: &Path, dest: &Path) -> Result<(), String> {
    use std::fs;
    match fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(err) if err.raw_os_error() == Some(18) => {
            // Cross-device rename (`EXDEV`): copy then remove source.
            copy_recursive(src, dest)?;
            let meta = fs::symlink_metadata(src).map_err(|e| e.to_string())?;
            if meta.is_dir() {
                fs::remove_dir_all(src).map_err(|e| e.to_string())
            } else {
                fs::remove_file(src).map_err(|e| e.to_string())
            }
        }
        Err(err) => Err(err.to_string()),
    }
}

#[cfg(unix)]
fn copy_recursive(src: &Path, dest: &Path) -> Result<(), String> {
    use std::fs;
    let meta = fs::symlink_metadata(src).map_err(|e| e.to_string())?;
    if meta.is_symlink() {
        let target = fs::read_link(src).map_err(|e| e.to_string())?;
        return std::os::unix::fs::symlink(target, dest).map_err(|e| e.to_string());
    }
    if meta.is_dir() {
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_recursive(&entry.path(), &dest.join(entry.file_name()))?;
        }
        return Ok(());
    }
    fs::copy(src, dest).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(any(unix, test))]
fn collision_name(name: &str, attempt: u32) -> String {
    if attempt == 0 {
        name.to_owned()
    } else {
        format!("{name}.{attempt}")
    }
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn format_trashinfo(abs_path: &Path, unix_secs: u64) -> String {
    let encoded = percent_encode_path(abs_path);
    let date = format_iso8601_utc(unix_secs);
    format!("[Trash Info]\nPath={encoded}\nDeletionDate={date}\n")
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn percent_encode_path(path: &Path) -> String {
    use std::fmt::Write;
    let raw = path.as_os_str().to_string_lossy();
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Converts UNIX epoch seconds to `YYYY-MM-DDTHH:MM:SS` (UTC) using Howard
/// Hinnant's civil-from-days algorithm.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn format_iso8601_utc(unix_secs: u64) -> String {
    let days = i64::try_from(unix_secs / 86_400).unwrap_or(0);
    let rem = unix_secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encodes_spaces_and_special_bytes_but_keeps_slashes() {
        assert_eq!(
            percent_encode_path(Path::new("/tmp/my file#1.txt")),
            "/tmp/my%20file%231.txt"
        );
    }

    #[test]
    fn formats_unix_epoch_and_known_utc_timestamp() {
        assert_eq!(format_iso8601_utc(0), "1970-01-01T00:00:00");
        assert_eq!(format_iso8601_utc(1_767_225_600), "2026-01-01T00:00:00");
    }

    #[test]
    fn formats_trashinfo_and_collision_names() {
        assert_eq!(collision_name("notes.md", 0), "notes.md");
        assert_eq!(collision_name("notes.md", 2), "notes.md.2");
        assert_eq!(
            format_trashinfo(Path::new("/tmp/a b.txt"), 0),
            "[Trash Info]\nPath=/tmp/a%20b.txt\nDeletionDate=1970-01-01T00:00:00\n"
        );
    }
}
