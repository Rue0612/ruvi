//! Plugin sidecars (decision 0025): helper executables, such as an AI harness
//! driver, that a plugin's config lists by `url` and `version`.
//!
//! A plugin names the keys of its config that hold them in
//! `ruvi-plugin.toml` (`[sidecars] config = ["agents", "tools"]`). Each table
//! under them with a `url` is a sidecar. Its repository has a [`SIDECAR_MANIFEST`] with
//! the executable's name and the release assets; Ruvi installs it like a
//! plugin's executable (decision 0014): the source at the release commit plus
//! the asset for this platform, checked by SHA-256. Ruvi never runs a sidecar:
//! the plugin finds it at `<data>/plugin-sidecars/<plugin>/<name>/bin/<executable>`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::lock::LockedSidecar;
use super::plugin_manifest::{
    MAX_MANIFEST_LEN, Release, SidecarsDecl, check_assets, valid_file_name,
};
use super::plugins::release::{BinaryInstall, InstalledBinary, github_release_base};
use super::plugins::{MANIFEST_FILE, PluginSpec, Resolved, SOURCE_DIR, valid_name};
use super::servers::current_platform;
use super::{GitSource, PackageError, store};
use crate::site::Site;

/// File name of the manifest at the root of a sidecar's repository.
pub const SIDECAR_MANIFEST: &str = "ruvi-sidecar.toml";
/// Directory, next to the plugins directory, that holds every sidecar.
pub const SIDECARS_DIR: &str = "plugin-sidecars";
/// Directory, inside a sidecar package, where its executable goes.
pub const BIN_DIR: &str = "bin";
/// Current sidecar package format.
pub const SIDECAR_FORMAT: u32 = 1;
/// Config key of a sidecar table that makes it a sidecar.
const URL_KEY: &str = "url";
/// Config key of a sidecar table with its release requirement.
const VERSION_KEY: &str = "version";
/// Config key of a sidecar table that, when `false`, leaves the program that
/// the sidecar runs to the user.
const DOWNLOAD_KEY: &str = "download";
/// Config key of a sidecar table with the sites that the plugin's service
/// reaches for it.
const SITES_KEY: &str = "sites";

/// One sidecar a plugin's config asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarSpec {
    /// Plugin whose config lists it.
    pub plugin: String,
    /// Its table's name in that config (`claude`).
    pub name: String,
    /// Git repository.
    pub url: String,
    /// Release requirement, like a plugin's `version`.
    pub version: String,
    /// Whether Ruvi also installs the program it runs (decision 0058).
    pub download: bool,
}

impl SidecarSpec {
    /// How reports name it: `<plugin>/<name>`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.plugin, self.name)
    }

    /// The plugin entry used to check the URL and resolve the release. It
    /// carries the plugin's name, so errors point at the plugin to update.
    #[must_use]
    pub fn as_plugin_spec(&self) -> PluginSpec {
        PluginSpec {
            name: self.plugin.clone(),
            url: self.url.clone(),
            version: Some(self.version.clone()),
            ..PluginSpec::default()
        }
    }
}

/// `ruvi-sidecar.toml`. Tables other than these two belong to the plugin.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct SidecarManifestFile {
    /// Who the sidecar is.
    pub sidecar: SidecarAbout,
    /// Prebuilt executables in its releases.
    pub release: Release,
}

/// `[sidecar]` of `ruvi-sidecar.toml`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SidecarAbout {
    /// File name the executable is installed as, in `bin/`.
    pub executable: String,
}

impl SidecarManifestFile {
    /// Reads and checks `<source>/ruvi-sidecar.toml`.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] when the file is missing, too large, not a
    /// regular file, or invalid.
    pub fn load(source: &Path, label: &str) -> Result<Self, PackageError> {
        let bad = |message: String| PackageError::Plugin {
            name: label.to_owned(),
            message: format!("{SIDECAR_MANIFEST}: {message}"),
        };
        let path = source.join(SIDECAR_MANIFEST);
        let meta = std::fs::symlink_metadata(&path).map_err(|e| bad(e.to_string()))?;
        if !meta.is_file() {
            return Err(bad("must be a regular file".to_owned()));
        }
        if meta.len() > MAX_MANIFEST_LEN {
            return Err(bad(format!("larger than {MAX_MANIFEST_LEN} bytes")));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| bad(e.to_string()))?;
        let file: Self = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
        if !valid_file_name(&file.sidecar.executable) {
            return Err(bad(format!(
                "sidecar.executable `{}` is not a file name",
                file.sidecar.executable
            )));
        }
        check_assets(&file.release, "release.assets").map_err(bad)?;
        Ok(file)
    }
}

/// What an installed sidecar records about itself (`installed.toml`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledSidecar {
    /// Package format ([`SIDECAR_FORMAT`]).
    pub format: u32,
    /// Plugin whose config lists it.
    pub plugin: String,
    /// Its table's name in that config.
    pub name: String,
    /// Repository it was fetched from.
    pub url: String,
    /// Release version it resolved to.
    pub version: String,
    /// Commit that is checked out.
    pub rev: String,
    /// Executable's file name, in `bin/`.
    pub executable: String,
    /// The asset downloaded for this platform.
    pub binary: InstalledBinary,
}

/// The sidecars `spec`'s config lists under the keys of `decl`, in the order of
/// the keys and then of their names. Tables without a `url` are not sidecars
/// and are skipped. A name counts once, since it names the sidecar's folder:
/// the same one under a later key is an error.
#[must_use]
pub fn sidecar_specs(
    spec: &PluginSpec,
    decl: &SidecarsDecl,
) -> Vec<Result<SidecarSpec, PackageError>> {
    let mut first_key = BTreeMap::new();
    let mut found = Vec::new();
    for key in &decl.config {
        let tables = spec.config.get(key).and_then(toml::Value::as_table);
        for (name, value) in tables.into_iter().flatten() {
            let Some(sidecar) = sidecar_spec(spec, name, value) else {
                continue;
            };
            let first = *first_key.entry(name).or_insert(key);
            found.push(if first == key {
                sidecar
            } else {
                Err(PackageError::Plugin {
                    name: format!("{}/{name}", spec.name),
                    message: format!("`{first}` and `{key}` both have a `{name}`: rename one"),
                })
            });
        }
    }
    found
}

/// The sidecar `name` that the table `value` describes. `None` without a `url`.
fn sidecar_spec(
    spec: &PluginSpec,
    name: &str,
    value: &toml::Value,
) -> Option<Result<SidecarSpec, PackageError>> {
    let table = value.as_table()?;
    let url = table.get(URL_KEY)?;
    let bad = |message: &str| PackageError::Plugin {
        name: format!("{}/{name}", spec.name),
        message: message.to_owned(),
    };
    let download = table
        .get(DOWNLOAD_KEY)
        .map_or(Some(true), toml::Value::as_bool);
    Some(match (url.as_str(), table.get(VERSION_KEY)) {
        _ if download.is_none() => Err(bad("`download` must be `true` or `false`")),
        _ if !valid_name(name) => Err(bad(
            "the table name must be ASCII letters, digits, `_` or `-`",
        )),
        (None, _) => Err(bad("`url` must be a string")),
        (Some(_), None) => Err(bad(
            "needs `version = \"1.2\"`: a sidecar comes from a release",
        )),
        (Some(url), Some(version)) => version.as_str().map_or_else(
            || Err(bad("`version` must be a string")),
            |version| {
                Ok(SidecarSpec {
                    plugin: spec.name.clone(),
                    name: name.to_owned(),
                    url: url.to_owned(),
                    version: version.to_owned(),
                    download: download.unwrap_or(true),
                })
            },
        ),
    })
}

/// The sites that `tables`, under a key of `decl.config`, list for the sidecars of
/// `plugin`, all together. A table without a `url` counts too: it is for a
/// program that the user installed, which the service runs like the others.
///
/// # Errors
/// [`PackageError::Plugin`] when a `sites` is not a list of site names.
pub(super) fn sidecar_sites(
    plugin: &str,
    tables: Option<&toml::Value>,
) -> Result<BTreeSet<Site>, PackageError> {
    let mut found = BTreeSet::new();
    let tables = tables.and_then(toml::Value::as_table);
    for (name, value) in tables.into_iter().flatten() {
        let Some(sites) = value.as_table().and_then(|table| table.get(SITES_KEY)) else {
            continue;
        };
        let sites: Vec<Site> =
            sites
                .clone()
                .try_into()
                .map_err(|error: toml::de::Error| PackageError::Plugin {
                    name: format!("{plugin}/{name}"),
                    message: format!("{SITES_KEY}: {}", error.message()),
                })?;
        found.extend(sites);
    }
    Ok(found)
}

/// Where sidecars live, given the plugins directory: its sibling
/// [`SIDECARS_DIR`] (`~/.local/share/ruvi/plugin-sidecars`).
#[must_use]
pub fn sidecars_root(plugins_dir: &Path) -> PathBuf {
    plugins_dir.with_file_name(SIDECARS_DIR)
}

/// Reads the manifest of the sidecar installed at `<root>/<plugin>/<name>`.
#[must_use]
pub fn read_installed(root: &Path, plugin: &str, name: &str) -> Option<InstalledSidecar> {
    if !valid_name(plugin) || !valid_name(name) {
        return None;
    }
    let text = std::fs::read_to_string(root.join(plugin).join(name).join(MANIFEST_FILE)).ok()?;
    toml::from_str::<InstalledSidecar>(&text)
        .ok()
        .filter(|m| m.plugin == plugin && m.name == name)
}

/// Every installed sidecar, sorted by plugin then name.
#[must_use]
pub fn installed_sidecars(root: &Path) -> Vec<InstalledSidecar> {
    let names = |dir: &Path| -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                    .filter(|n| valid_name(n))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut found: Vec<InstalledSidecar> = names(root)
        .iter()
        .flat_map(|plugin| {
            names(&root.join(plugin))
                .into_iter()
                .filter_map(move |name| read_installed(root, plugin, &name))
        })
        .collect();
    found.sort_by(|a, b| (&a.plugin, &a.name).cmp(&(&b.plugin, &b.name)));
    found
}

/// Fetches the release `resolved` of `spec`, downloads its executable for
/// this platform and swaps the result into `<root>/<plugin>/<name>`.
///
/// # Errors
/// A `rev` resolution (no release), a repository not on GitHub, a failed
/// fetch, an invalid `ruvi-sidecar.toml`, or a download that does not match
/// its checksum. The installed version, if any, is unchanged on failure.
pub fn install_sidecar(
    root: &Path,
    spec: &SidecarSpec,
    resolved: &Resolved,
    locked: Option<&LockedSidecar>,
) -> Result<InstalledSidecar, PackageError> {
    let base = resolved
        .tag
        .as_deref()
        .and_then(|tag| github_release_base(&spec.url, tag));
    install_sidecar_from(root, spec, resolved, locked, base.as_deref())
}

/// [`install_sidecar`] with the release download base given (tests use a
/// local directory).
pub(crate) fn install_sidecar_from(
    root: &Path,
    spec: &SidecarSpec,
    resolved: &Resolved,
    locked: Option<&LockedSidecar>,
    release_base: Option<&str>,
) -> Result<InstalledSidecar, PackageError> {
    let label = spec.label();
    let (Some(version), Some(base)) = (&resolved.version, release_base) else {
        return Err(PackageError::NotInstallable {
            name: label,
            message: format!(
                "sidecars are downloaded from GitHub releases; `{}` has none to use",
                spec.url
            ),
        });
    };
    let fail = |e: std::io::Error| PackageError::Install {
        name: label.clone(),
        message: e.to_string(),
    };
    let plugin_root = root.join(&spec.plugin);
    let staging = store::staging_dir(&plugin_root).map_err(fail)?;
    let package = staging.path().join(&spec.name);
    let source = package.join(SOURCE_DIR);
    GitSource {
        url: spec.url.clone(),
        rev: resolved.rev.clone(),
        tag: None,
    }
    .fetch(&source)?;
    let file = SidecarManifestFile::load(&source, &label)?;
    let platform = current_platform();
    let program = format!("{BIN_DIR}/{}", file.sidecar.executable);
    let binary = BinaryInstall {
        name: &label,
        release: &file.release,
        program: &program,
        base,
        platform: &platform,
        locked_sha256: locked
            .filter(|l| l.url == spec.url && l.rev.eq_ignore_ascii_case(&resolved.rev))
            .and_then(|l| l.binaries.get(&platform))
            .map(String::as_str),
    }
    .run(&package, staging.path())?;
    let installed = InstalledSidecar {
        format: SIDECAR_FORMAT,
        plugin: spec.plugin.clone(),
        name: spec.name.clone(),
        url: spec.url.clone(),
        version: version.clone(),
        rev: resolved.rev.clone(),
        executable: file.sidecar.executable,
        binary,
    };
    let text = toml::to_string(&installed).map_err(|e| PackageError::Install {
        name: label.clone(),
        message: e.to_string(),
    })?;
    std::fs::write(package.join(MANIFEST_FILE), text).map_err(fail)?;
    store::commit(&plugin_root, &spec.name, &package).map_err(fail)?;
    Ok(installed)
}

#[cfg(test)]
#[path = "sidecars_tests.rs"]
mod tests;
