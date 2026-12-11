//! External plugins: optional integrations (an AI harness, say) that the user
//! declares in `config.toml` as `[[plugin]]` with a repository and an exact
//! commit.
//!
//! Installing a plugin only **fetches its source** at that commit and checks
//! the commit hash. Nothing from the plugin is built or run: running plugins
//! needs the RPC and sandbox layers (T7.1/T7.2). Plugins use the same atomic
//! store, `.prev` rollback and `packages.lock` as every other package.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{GitSource, PackageError, store};

/// Name of the manifest Ruvi writes next to a plugin's source.
pub const MANIFEST_FILE: &str = "installed.toml";
/// Directory, inside a plugin package, that holds the checked-out source.
pub const SOURCE_DIR: &str = "source";
/// Current plugin package format.
pub const PLUGIN_FORMAT: u32 = 1;

/// A `[[plugin]]` entry: where a plugin comes from and the exact commit.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginSpec {
    /// Plugin name: ASCII letters, digits, `_` and `-`.
    pub name: String,
    /// Git repository (`https://`, `ssh://`, `git@host:path` or an absolute path).
    pub url: String,
    /// Full 40-character commit hash. Tags and branches are not accepted,
    /// because they can move.
    pub rev: String,
}

/// What an installed plugin records about itself.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifest {
    /// Package format ([`PLUGIN_FORMAT`]).
    pub format: u32,
    /// Plugin name.
    pub name: String,
    /// Repository it was fetched from.
    pub url: String,
    /// Commit that is checked out.
    pub rev: String,
}

impl PluginSpec {
    /// Checks the entry before anything touches the network or the disk.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] saying which field is wrong.
    pub fn validate(&self) -> Result<(), PackageError> {
        let bad = |message: &str| PackageError::Plugin {
            name: self.name.clone(),
            message: message.to_owned(),
        };
        if !valid_name(&self.name) {
            return Err(bad(
                "name must be ASCII letters, digits, `_` or `-`, and not start with `-`",
            ));
        }
        let url = self.url.as_str();
        let remote = url.starts_with("https://")
            || url.starts_with("ssh://")
            || url.strip_prefix("git@").is_some_and(|r| r.contains(':'));
        if !remote && !Path::new(url).is_absolute() {
            return Err(bad(
                "url must start with https://, ssh:// or git@, or be an absolute path",
            ));
        }
        if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(bad("url must not contain spaces or control characters"));
        }
        if self.rev.len() != 40 || !self.rev.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad(
                "rev must be a full 40-character commit hash (tags and branches can move)",
            ));
        }
        Ok(())
    }
}

/// Names are used as directory names, so they are restricted like the other packages'.
#[must_use]
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The first 12 characters of a commit, as shown to the user.
#[must_use]
pub fn short_rev(rev: &str) -> String {
    rev.chars().take(12).collect()
}

/// Reads the manifest of the plugin installed at `<root>/<name>`.
#[must_use]
pub fn read_manifest(root: &Path, name: &str) -> Option<PluginManifest> {
    if !valid_name(name) {
        return None;
    }
    let text = std::fs::read_to_string(root.join(name).join(MANIFEST_FILE)).ok()?;
    toml::from_str::<PluginManifest>(&text)
        .ok()
        .filter(|m| m.name == name)
}

/// Where the source of the installed plugin `name` is.
#[must_use]
pub fn source_dir(root: &Path, name: &str) -> PathBuf {
    root.join(name).join(SOURCE_DIR)
}

/// Fetches `spec` into a staging directory and swaps it into `<root>/<name>`.
/// Runs no code from the plugin.
///
/// # Errors
/// An invalid entry, a failed fetch, or a commit that is not the pinned one.
/// The installed version, if any, is unchanged on failure.
pub fn install_plugin(root: &Path, spec: &PluginSpec) -> Result<PluginManifest, PackageError> {
    spec.validate()?;
    let fail = |e: std::io::Error| PackageError::Install {
        name: spec.name.clone(),
        message: e.to_string(),
    };
    let staging = store::staging_dir(root).map_err(fail)?;
    let package = staging.path().join(&spec.name);
    GitSource {
        url: spec.url.clone(),
        rev: spec.rev.clone(),
        tag: None,
    }
    .fetch(&package.join(SOURCE_DIR))?;
    let manifest = PluginManifest {
        format: PLUGIN_FORMAT,
        name: spec.name.clone(),
        url: spec.url.clone(),
        rev: spec.rev.clone(),
    };
    let text = toml::to_string(&manifest).map_err(|e| PackageError::Install {
        name: spec.name.clone(),
        message: e.to_string(),
    })?;
    std::fs::write(package.join(MANIFEST_FILE), text).map_err(fail)?;
    store::commit(root, &spec.name, &package).map_err(fail)?;
    Ok(manifest)
}

#[cfg(test)]
#[path = "plugins_tests.rs"]
mod tests;
