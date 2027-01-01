//! The `config.toml` Ruvi ships (decision 0019).
//!
//! Plugins are always listed explicitly in `config.toml`; Ruvi never installs
//! one on its own. So the default home screen comes from a pre-made file:
//! when `config.toml` does not exist, Ruvi uses this text as its Layer 2 and,
//! after Frame 1, writes it to disk, where the user sees and edits it like any
//! config they wrote. An existing `config.toml` is never changed here.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use ruvi_core::persistence::create_private_dir;
use ruvi_core::sandbox::Unsandboxed;

use super::RuviConfig;

/// The text of the shipped `config.toml` on Linux (where the plugin sandbox
/// is available).
pub const SHIPPED_CONFIG: &str = include_str!("../../assets/default-config.toml");

/// The shipped `config.toml` on Windows (no native plugin sandbox, decision 0006).
const SHIPPED_CONFIG_WINDOWS: &str = "\
# Ruvi's settings. Ruvi wrote this file on its first start, because there was
# none. Change anything here: Ruvi writes to this file again only to save the
# theme you choose in `<leader>st`, and to migrate it to a newer format, which
# keeps the old text as config.toml.bak.
#
# Every option and its default: `:help options`. Plugins: `:help packages`.

# Format of this file. Ruvi updates it when it migrates the file (`:help config_version`).
config_version = 6

# The home screen Ruvi shows when it starts without a file. On Windows, Ruvi
# has no native plugin sandbox (run Ruvi under WSL for the Linux sandbox), so
# plugins stay off until you explicitly opt in (`:help plugin-sandbox`).
home = \"\"

# To enable the home screen without a sandbox on Windows, set `home = \"ruvi-home\"`
# above and uncomment this table:
# [plugin.ruvi-home]
# url               = \"https://github.com/Rue0612/ruvi-home\"
# version           = \"0.1\"
# allow             = [\"ui\"]
# allow_unsandboxed = true
";

/// The shipped `config.toml` on other systems without a sandbox yet (such as macOS).
const SHIPPED_CONFIG_OTHER: &str = "\
# Ruvi's settings. Ruvi wrote this file on its first start, because there was
# none. Change anything here: Ruvi writes to this file again only to save the
# theme you choose in `<leader>st`, and to migrate it to a newer format, which
# keeps the old text as config.toml.bak.
#
# Every option and its default: `:help options`. Plugins: `:help packages`.

# Format of this file. Ruvi updates it when it migrates the file (`:help config_version`).
config_version = 6

# The home screen Ruvi shows when it starts without a file. Ruvi has no plugin
# sandbox on this system yet, so plugins stay off until you explicitly opt in
# (`:help plugin-sandbox`).
home = \"\"

# To enable the home screen without a sandbox, set `home = \"ruvi-home\"` above
# and uncomment this table:
# [plugin.ruvi-home]
# url               = \"https://github.com/Rue0612/ruvi-home\"
# version           = \"0.1\"
# allow             = [\"ui\"]
# allow_unsandboxed = true
";

/// The opted-in `config.toml` written when the user accepts `ruvi-home`
/// unsandboxed on Windows.
const OPTED_IN_CONFIG_WINDOWS: &str = "\
# Ruvi's settings. Ruvi wrote this file on its first start, because there was
# none. Change anything here: Ruvi writes to this file again only to save the
# theme you choose in `<leader>st`, and to migrate it to a newer format, which
# keeps the old text as config.toml.bak.
#
# Every option and its default: `:help options`. Plugins: `:help packages`.

# Format of this file. Ruvi updates it when it migrates the file (`:help config_version`).
config_version = 6

# The home screen Ruvi shows when it starts without a file. Set `home = \"\"`
# to start on an empty buffer, or name another plugin that draws a home.
home = \"ruvi-home\"

# Plugins are always listed here: Ruvi installs nothing that this file does
# not name. Enabled without a sandbox on Windows by your choice; run Ruvi
# under WSL to get the Linux sandbox (`:help plugin-sandbox`).
[plugin.ruvi-home]
url               = \"https://github.com/Rue0612/ruvi-home\"
version           = \"0.1\"
allow             = [\"ui\"]
allow_unsandboxed = true
";

/// The opted-in `config.toml` written when the user accepts `ruvi-home`
/// unsandboxed on other systems without a sandbox yet (such as macOS).
const OPTED_IN_CONFIG_OTHER: &str = "\
# Ruvi's settings. Ruvi wrote this file on its first start, because there was
# none. Change anything here: Ruvi writes to this file again only to save the
# theme you choose in `<leader>st`, and to migrate it to a newer format, which
# keeps the old text as config.toml.bak.
#
# Every option and its default: `:help options`. Plugins: `:help packages`.

# Format of this file. Ruvi updates it when it migrates the file (`:help config_version`).
config_version = 6

# The home screen Ruvi shows when it starts without a file. Set `home = \"\"`
# to start on an empty buffer, or name another plugin that draws a home.
home = \"ruvi-home\"

# Plugins are always listed here: Ruvi installs nothing that this file does
# not name. Enabled without a sandbox by your choice (`:help plugin-sandbox`).
[plugin.ruvi-home]
url               = \"https://github.com/Rue0612/ruvi-home\"
version           = \"0.1\"
allow             = [\"ui\"]
allow_unsandboxed = true
";

/// The shipped `config.toml` text for `unsandboxed` (`None` on Linux).
#[must_use]
pub const fn shipped_config_text_for(unsandboxed: Option<Unsandboxed>) -> &'static str {
    match unsandboxed {
        None => SHIPPED_CONFIG,
        Some(Unsandboxed::Windows) => SHIPPED_CONFIG_WINDOWS,
        Some(Unsandboxed::Other) => SHIPPED_CONFIG_OTHER,
    }
}

/// The shipped `config.toml` text for the current platform.
#[must_use]
pub const fn shipped_config_text() -> &'static str {
    shipped_config_text_for(Unsandboxed::current())
}

/// The opted-in `config.toml` text enabling `ruvi-home` with
/// `allow_unsandboxed = true` on `unsandboxed`.
#[must_use]
pub const fn unsandboxed_home_config_text(unsandboxed: Unsandboxed) -> &'static str {
    match unsandboxed {
        Unsandboxed::Windows => OPTED_IN_CONFIG_WINDOWS,
        Unsandboxed::Other => OPTED_IN_CONFIG_OTHER,
    }
}

/// The settings of the shipped `config.toml` for `unsandboxed`.
#[must_use]
pub fn shipped_config_for(unsandboxed: Option<Unsandboxed>) -> RuviConfig {
    toml::from_str(shipped_config_text_for(unsandboxed)).unwrap_or_default()
}

/// The settings of the shipped `config.toml` for the current platform.
#[must_use]
pub fn shipped_config() -> RuviConfig {
    shipped_config_for(Unsandboxed::current())
}

/// Writes the platform-appropriate shipped `config.toml` to `path` when no
/// file is there yet. Returns whether it wrote it. Never replaces a file,
/// even one created meanwhile.
///
/// # Errors
/// When the directory cannot be created or the file cannot be written.
pub fn write_if_missing(path: &Path) -> io::Result<bool> {
    write_text_if_missing(path, shipped_config_text())
}

fn write_text_if_missing(path: &Path, text: &str) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let mut file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(err) => return Err(err),
    };
    file.write_all(text.as_bytes())?;
    Ok(true)
}

/// Persists the user's explicit first-run opt-in to run `ruvi-home`
/// unsandboxed on `unsandboxed`. Writes `path` only when it does not exist
/// yet or still holds the untouched platform-aware shipped config; never
/// overwrites a user-authored `config.toml`. Returns whether `path` was
/// written.
///
/// # Errors
/// When the directory cannot be created or the file cannot be read or written.
pub fn enable_unsandboxed_home(path: &Path, unsandboxed: Unsandboxed) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let opted_in = unsandboxed_home_config_text(unsandboxed);
    match fs::read_to_string(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => {
            fs::write(path, opted_in)?;
            Ok(true)
        }
        Ok(existing) if existing == shipped_config_text_for(Some(unsandboxed)) => {
            fs::write(path, opted_in)?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(err) => Err(err),
    }
}

/// Writes the shipped config to `config.toml` on the first start (no file
/// yet). Runs off the main thread after Frame 1; a failure is only logged.
pub fn write_on_first_start(paths: &super::XdgPaths) {
    let path = paths.config_file();
    match write_if_missing(&path) {
        Ok(true) => log::info!("wrote the shipped {}", path.display()),
        Ok(false) => {}
        Err(err) => log::warn!("cannot write {}: {err}", path.display()),
    }
}

#[cfg(test)]
#[path = "shipped_tests.rs"]
mod tests;
