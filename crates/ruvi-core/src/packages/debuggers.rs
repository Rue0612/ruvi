//! The debuggers Ruvi installs for itself (decision 0094).
//!
//! Each is an official release pinned to one version and SHA-256 in
//! `debuggers.toml`, which is part of Ruvi. They live in their own directory,
//! apart from the language servers, so nothing starts one as a server.
//! Downloading and unpacking are the same as for servers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::PackageError;
use super::servers::{self, Download};
use super::store;

/// File name of the manifest inside an installed debugger.
const MANIFEST: &str = "debugger.toml";

/// A debugger Ruvi can install.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DebuggerSpec {
    /// Its name, such as `codelldb`.
    pub name: String,
    /// The exact version.
    pub version: String,
    /// Releases by platform (see [`servers::current_platform`]).
    pub download: BTreeMap<String, Download>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    debugger: Vec<DebuggerSpec>,
}

/// The debuggers in the format of `debuggers.toml`.
///
/// # Errors
/// [`PackageError::Catalog`] for invalid TOML, names, paths, URLs or checksums.
fn parse(text: &str) -> Result<Vec<DebuggerSpec>, PackageError> {
    let file: CatalogFile =
        toml::from_str(text).map_err(|e| PackageError::Catalog(e.to_string()))?;
    for spec in &file.debugger {
        if !servers::valid_name(&spec.name) {
            return Err(PackageError::Catalog(format!(
                "debugger `{}`: invalid name",
                spec.name
            )));
        }
        for (platform, download) in &spec.download {
            download.validate().map_err(|what| {
                PackageError::Catalog(format!("debugger `{}`: {platform}: {what}", spec.name))
            })?;
        }
    }
    Ok(file.debugger)
}

/// The debuggers Ruvi knows.
#[must_use]
pub fn catalog() -> Vec<DebuggerSpec> {
    parse(include_str!("debuggers.toml")).unwrap_or_default()
}

/// A debugger on this machine.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledDebugger {
    /// The version.
    pub version: String,
    /// The adapter's executable, relative to the debugger's directory.
    bin: String,
}

/// The installed debugger `name` in `dir`, if there is one.
#[must_use]
pub fn installed(dir: &Path, name: &str) -> Option<InstalledDebugger> {
    if !servers::valid_name(name) {
        return None;
    }
    let text = std::fs::read_to_string(dir.join(name).join(MANIFEST)).ok()?;
    let found: InstalledDebugger = toml::from_str(&text).ok()?;
    servers::contained(&found.bin).then_some(found)
}

/// The adapter to start for `spec`: only the version this Ruvi pins.
#[must_use]
pub fn program(dir: &Path, spec: &DebuggerSpec) -> Option<PathBuf> {
    let found = installed(dir, &spec.name).filter(|found| found.version == spec.version)?;
    let program = dir.join(&spec.name).join(found.bin);
    program.is_file().then_some(program)
}

/// Installs `spec` in `dir`, replacing another version. The installed one
/// stays as it was until the new one is complete.
///
/// The caller holds the [`super::guard::PackageGuard`].
///
/// # Errors
/// [`PackageError::NotInstallable`] without a release for `platform`,
/// [`PackageError::Install`] for the rest.
pub fn install(dir: &Path, spec: &DebuggerSpec, platform: &str) -> Result<(), PackageError> {
    let name = &spec.name;
    let err = |message: String| PackageError::Install {
        name: name.clone(),
        message,
    };
    let download = spec
        .download
        .get(platform)
        .ok_or_else(|| PackageError::NotInstallable {
            name: name.clone(),
            message: format!("Ruvi can't install the debugger `{name}` on {platform} yet"),
        })?;
    let work = store::staging_dir(dir).map_err(|e| err(e.to_string()))?;
    let pkg = work.path().join("pkg");
    std::fs::create_dir_all(&pkg).map_err(|e| err(e.to_string()))?;
    download.install_into(work.path(), &pkg).map_err(err)?;
    let manifest = InstalledDebugger {
        version: spec.version.clone(),
        bin: download.bin.clone(),
    };
    let text = toml::to_string(&manifest).map_err(|e| err(e.to_string()))?;
    std::fs::write(pkg.join(MANIFEST), text).map_err(|e| err(e.to_string()))?;
    store::commit(dir, name, &pkg).map_err(|e| err(e.to_string()))?;
    forget_previous(dir, name).map_err(|e| err(e.to_string()))
}

/// Removes the debugger `name`. Returns `false` when it was not installed.
///
/// The caller holds the [`super::guard::PackageGuard`].
///
/// # Errors
/// [`PackageError::Install`] when its files can't be moved or deleted.
pub fn remove(dir: &Path, name: &str) -> Result<bool, PackageError> {
    if installed(dir, name).is_none() {
        return Ok(false);
    }
    store::remove(dir, name)
        .and_then(|removed| forget_previous(dir, name).map(|()| removed))
        .map_err(|e| PackageError::Install {
            name: name.to_owned(),
            message: e.to_string(),
        })
}

/// Only the pinned version ever runs, and an old one takes over 100 MB.
fn forget_previous(dir: &Path, name: &str) -> std::io::Result<()> {
    if store::has_previous(dir, name) {
        std::fs::remove_dir_all(store::prev_path(dir, name))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "debuggers_tests.rs"]
mod tests;
