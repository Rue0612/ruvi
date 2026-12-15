//! The `config.toml` Ruvi ships (decision 0019).
//!
//! Plugins are always listed explicitly in `config.toml`; Ruvi never installs
//! one on its own. So the default home screen comes from a pre-made file:
//! when `config.toml` does not exist, Ruvi uses this text as its Layer 2 and,
//! after Frame 1, writes it to disk, where the user sees and edits it like any
//! config they wrote. An existing `config.toml` is never changed.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use super::RuviConfig;

/// The text of the shipped `config.toml`.
pub const SHIPPED_CONFIG: &str = include_str!("../../assets/default-config.toml");

/// The settings of [`SHIPPED_CONFIG`].
#[must_use]
pub fn shipped_config() -> RuviConfig {
    toml::from_str(SHIPPED_CONFIG).unwrap_or_default()
}

/// Writes [`SHIPPED_CONFIG`] to `path` when no file is there yet. Returns
/// whether it wrote it. Never replaces a file, even one created meanwhile.
///
/// # Errors
/// When the directory cannot be created or the file cannot be written.
pub fn write_if_missing(path: &Path) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(err) => return Err(err),
    };
    file.write_all(SHIPPED_CONFIG.as_bytes())?;
    Ok(true)
}

/// Writes the shipped config to `config.toml` on the first start (no file
/// yet). Runs off the main thread after Frame 1; a failure is only logged.
pub fn write_on_first_start(paths: &super::XdgPaths) {
    let path = paths.config_file();
    match write_if_missing(&path) {
        Ok(true) => tracing::info!(path = %path.display(), "wrote the shipped config.toml"),
        Ok(false) => {}
        Err(err) => tracing::warn!(path = %path.display(), "cannot write config.toml: {err}"),
    }
}

#[cfg(test)]
#[path = "shipped_tests.rs"]
mod tests;
