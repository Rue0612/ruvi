//! Folders and files that only their owner can read.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Creates `dir` and any missing parent directories with `0o700` permissions on Unix.
pub fn ensure_secure_dir(dir: &Path) -> Result<(), std::io::Error> {
    ruvi_core::persistence::create_private_dir(dir)
}

/// Writes `bytes` to `path`, creating parent dirs (`0o700`) and file mode (`0o600`).
pub fn write_secure_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_secure_dir(parent)?;
    }

    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}
