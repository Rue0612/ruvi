//! External plugins: optional integrations (an AI harness, say) that the user
//! declares in `config.toml` as `[plugin.<name>]`.
//!
//! Plugins are versioned by **releases**, the way cargo versions crates:
//! `version = "1.2"` is a semver requirement (`^1.2`) resolved against the
//! repository's release tags (`v1.2.3` or `1.2.3`). The resolved version and
//! its full commit hash go into `packages.lock`; later installs use the locked
//! commit and refuse a tag that has since moved to another commit. Only
//! `--update-plugin` moves to a newer matching release. `rev` (a full commit
//! hash) is an escape hatch for repositories without release tags.
//!
//! Installing a plugin **fetches its source** and checks the commit hash.
//! A plugin that ships prebuilt executables (`[release]` in its
//! `ruvi-plugin.toml`) also gets the one for this platform from the release,
//! checked by SHA-256 ([`release`], decision 0014). Nothing from the plugin is
//! built or run on install. Plugins use the same atomic store, `.prev`
//! rollback and `packages.lock` as every other package.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use super::git::git;
use super::plugin_manifest::{MANIFEST_NAME, PluginManifestFile};
use super::services::{self, InstalledService};
use super::{GitSource, PackageError, store};
use crate::plugin_api::Capability;
use crate::plugin_env::valid_env_name;
use crate::site::Site;

#[path = "plugin_config.rs"]
mod project_config;
pub(super) use project_config::expand_tilde;
pub use project_config::{PluginProjectOverride, ResolvedPluginSpec, ServiceTable};
#[path = "plugin_release.rs"]
pub mod release;
pub use release::{InstalledBinary, ReleaseTag};

/// Name of the manifest Ruvi writes next to a plugin's source.
pub const MANIFEST_FILE: &str = "installed.toml";
/// Directory, inside a plugin package, that holds the checked-out source.
pub const SOURCE_DIR: &str = "source";
/// Current plugin package format.
pub const PLUGIN_FORMAT: u32 = 1;

/// A `[plugin.<name>]` entry: where a plugin comes from and which release.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PluginSpec {
    /// Plugin name: ASCII letters, digits, `_` and `-`. In a
    /// `[plugin.<name>]` table it is the table key and not written inside.
    #[serde(default)]
    pub name: String,
    /// Git repository (`https://`, `ssh://`, `git@host:path` or an absolute path).
    pub url: String,
    /// Release requirement, like cargo's: `"1.2"` means `^1.2`, `"=1.2.3"`
    /// is exact. Resolved against the repository's semver release tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Escape hatch for repositories without releases: a full 40-character
    /// commit hash. Cannot be combined with `version`. Branches and tags are
    /// not accepted here, because they can move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// Capabilities the user grants this plugin (`allow = ["ui"]`). The
    /// plugin gets only those that its `ruvi-plugin.toml` also requests.
    /// Empty by default: a plugin can do nothing until allowed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<Capability>,
    /// Sites the plugin may reach (`sites = ["api.example.com"]`), among those
    /// its `ruvi-plugin.toml` lists. Empty by default: it reaches none
    /// (`:help plugin-sites`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<Site>,
    /// Names of environment variables passed to the plugin on top of the
    /// basic ones (`env = ["ANTHROPIC_API_KEY"]`). Values come from Ruvi's
    /// own environment, never from the config. Empty by default
    /// (`:help plugin-env`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// Lets the plugin's service run, with what it is given
    /// (`[plugin.<name>.service]`, `:help plugin-service`). Without it the
    /// service never starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceSpec>,
    /// Lets the plugin run where Ruvi cannot sandbox it: macOS, native
    /// Windows, and Linux with neither Landlock nor bubblewrap. It does not
    /// start there without this. `false` by default (decision 0006, `:help
    /// plugin-sandbox`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_unsandboxed: bool,
    /// Plugin-specific configuration passed to the plugin on `initialize`
    /// as a JSON object (`{}` when empty).
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub config: toml::Table,
    /// Per-project overrides of `allow`, `sites`, `env` and `config`
    /// (`[[plugin.<name>.projects]]`, decision 0013).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<PluginProjectOverride>,
}

/// `[plugin.<name>.service]`: what the user gives the plugin's service. It is
/// apart from what the plugin itself gets: neither has the other's.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceSpec {
    /// Capabilities the service gets, among
    /// [`services::SERVICE_CAPABILITIES`] and only those that its
    /// `ruvi-plugin.toml` requests.
    #[serde(default)]
    pub allow: Vec<Capability>,
}

impl ServiceSpec {
    fn validate(&self, plugin: &str, table: &str) -> Result<(), PackageError> {
        services::check_capabilities(&self.allow).map_err(|e| PackageError::Plugin {
            name: plugin.to_owned(),
            message: format!("{table}.allow: {e}"),
        })
    }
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
    /// Release version it was resolved to (`None` for a `rev` entry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The prebuilt executable downloaded from the release, if the plugin
    /// ships one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<InstalledBinary>,
    /// The files of its service downloaded from the release, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<InstalledService>,
}

/// The release and commit a [`PluginSpec`] resolved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Release version (`None` for a `rev` entry).
    pub version: Option<String>,
    /// Full commit hash.
    pub rev: String,
    /// Release tag name (`None` for a `rev` entry).
    pub tag: Option<String>,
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
        if let Some(name) = self.env.iter().find(|name| !valid_env_name(name)) {
            return Err(bad(&format!(
                "env: `{name}` is not a variable name (ASCII letters, digits and `_`, not starting with a digit)"
            )));
        }
        if let Some(service) = &self.service {
            service.validate(&self.name, "service")?;
        }
        for project in &self.projects {
            project.validate(&self.name)?;
        }
        match (&self.version, &self.rev) {
            (Some(_), Some(_)) => {
                return Err(bad("use either `version` or `rev`, not both"));
            }
            (None, None) => {
                return Err(bad(
                    "needs `version = \"1.2\"` (a release) or `rev` (a full commit hash)",
                ));
            }
            (Some(v), None) => {
                VersionReq::parse(v).map_err(|e| bad(&format!("invalid version `{v}`: {e}")))?;
            }
            (None, Some(rev)) => {
                if !is_full_hash(rev) {
                    return Err(bad(
                        "rev must be a full 40-character commit hash (tags and branches can move; use `version` for releases)",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn is_full_hash(s: &str) -> bool {
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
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

/// What the user sees as a plugin's version: the release, else a short commit.
#[must_use]
pub fn label(version: Option<&str>, rev: &str) -> String {
    version.map_or_else(|| short_rev(rev), str::to_owned)
}

/// Release tags of the repository at `url`: version to tag and full commit hash.
/// Annotated tags are resolved to the commit they point at. Tags that are not
/// semver (`v1.2.3` or `1.2.3`) are ignored.
///
/// # Errors
/// [`PackageError::Git`] when `git ls-remote` fails.
pub fn list_releases(url: &str) -> Result<BTreeMap<Version, ReleaseTag>, PackageError> {
    // An empty directory of its own: `git` obeys the config of the repository
    // it runs in, and the open folder is not trusted.
    let dir = tempfile::tempdir().map_err(|e| PackageError::Git {
        url: url.to_owned(),
        message: e.to_string(),
    })?;
    let output = git(dir.path(), url, &["ls-remote", "--tags", "--", url])?;
    Ok(parse_releases(&output))
}

fn parse_releases(ls_remote: &str) -> BTreeMap<Version, ReleaseTag> {
    let mut direct: BTreeMap<Version, ReleaseTag> = BTreeMap::new();
    let mut peeled: BTreeMap<Version, ReleaseTag> = BTreeMap::new();
    for line in ls_remote.lines() {
        let Some((hash, name)) = line.split_once('\t') else {
            continue;
        };
        let Some(tag) = name.strip_prefix("refs/tags/") else {
            continue;
        };
        let (tag, is_peeled) = tag.strip_suffix("^{}").map_or((tag, false), |t| (t, true));
        let Ok(version) = Version::parse(tag.strip_prefix('v').unwrap_or(tag)) else {
            continue;
        };
        if !is_full_hash(hash) {
            continue;
        }
        let map = if is_peeled { &mut peeled } else { &mut direct };
        map.insert(
            version,
            ReleaseTag {
                rev: hash.to_ascii_lowercase(),
                tag: tag.to_owned(),
            },
        );
    }
    direct.extend(peeled);
    direct
}

/// Whether the release `version` satisfies the requirement `req`.
#[must_use]
pub fn satisfies(req: &str, version: &str) -> bool {
    match (VersionReq::parse(req), Version::parse(version)) {
        (Ok(req), Ok(version)) => req.matches(&version),
        _ => false,
    }
}

/// Decides which release and commit `spec` means.
///
/// - A `rev` entry is itself.
/// - With `newest = false` and a lock entry that still satisfies the
///   requirement, the locked release is used, and the tag must still point at
///   the locked commit (a moved tag is an error, never silently followed).
/// - Otherwise the newest release matching the requirement is used.
///
/// # Errors
/// An invalid entry, `git ls-remote` failing, no matching release, or a moved tag.
pub fn resolve(
    spec: &PluginSpec,
    locked: Option<&super::lock::LockedPlugin>,
    newest: bool,
) -> Result<Resolved, PackageError> {
    spec.validate()?;
    let fail = |message: String| PackageError::Plugin {
        name: spec.name.clone(),
        message,
    };
    if let Some(rev) = &spec.rev {
        return Ok(Resolved {
            version: None,
            rev: rev.clone(),
            tag: None,
        });
    }
    let req_text = spec.version.as_deref().unwrap_or_default();
    let req = VersionReq::parse(req_text).map_err(|e| fail(e.to_string()))?;
    let releases = list_releases(&spec.url)?;
    if !newest
        && let Some(l) = locked
        && l.url == spec.url
        && let Some(version) = l.version.as_deref()
        && satisfies(req_text, version)
    {
        let now = Version::parse(version).ok().and_then(|v| releases.get(&v));
        if let Some(now) = now
            && !now.rev.eq_ignore_ascii_case(&l.rev)
        {
            return Err(fail(format!(
                "release {version} now points to commit {} but packages.lock has {}; \
                 the tag was moved. Refusing to install. If you trust the change, run \
                 `ruvi --update-plugin {}` or remove the plugin from packages.lock",
                short_rev(&now.rev),
                short_rev(&l.rev),
                spec.name
            )));
        }
        return Ok(Resolved {
            version: Some(version.to_owned()),
            rev: l.rev.clone(),
            tag: now.map(|t| t.tag.clone()),
        });
    }
    releases
        .iter()
        .rev()
        .find(|(v, _)| req.matches(v))
        .map(|(v, t)| Resolved {
            version: Some(v.to_string()),
            rev: t.rev.clone(),
            tag: Some(t.tag.clone()),
        })
        .ok_or_else(|| {
            fail(format!(
                "no release matches version `{req_text}` in {} (releases are tags like v1.2.3; \
                 found {})",
                spec.url,
                if releases.is_empty() {
                    "none".to_owned()
                } else {
                    releases
                        .keys()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ))
        })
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

/// Fetches the commit `resolved` for `spec` into a staging directory, adds
/// the release executable for this platform when the plugin ships one, and
/// swaps the result into `<root>/<name>`. The files of its service go in
/// place just before ([`services`]). Runs no code from the plugin.
///
/// `locked` is the plugin's `packages.lock` entry: its hash for this
/// platform, when it pins the same commit, is the one the download must have.
///
/// # Errors
/// An invalid entry, a failed fetch, a commit that is not the pinned one, an
/// invalid `ruvi-plugin.toml`, or a release executable that cannot be
/// downloaded or does not match its checksum. The installed version, if any,
/// is unchanged on failure.
pub fn install_plugin(
    root: &Path,
    spec: &PluginSpec,
    resolved: &Resolved,
    locked: Option<&super::lock::LockedPlugin>,
) -> Result<PluginManifest, PackageError> {
    let base = resolved
        .tag
        .as_deref()
        .and_then(|tag| release::github_release_base(&spec.url, tag));
    install_plugin_from(root, spec, resolved, locked, base.as_deref())
}

/// [`install_plugin`] with the release download base given (tests use a
/// local directory).
pub(super) fn install_plugin_from(
    root: &Path,
    spec: &PluginSpec,
    resolved: &Resolved,
    locked: Option<&super::lock::LockedPlugin>,
    release_base: Option<&str>,
) -> Result<PluginManifest, PackageError> {
    spec.validate()?;
    let fail = |e: std::io::Error| PackageError::Install {
        name: spec.name.clone(),
        message: e.to_string(),
    };
    let staging = store::staging_dir(root).map_err(fail)?;
    let package = staging.path().join(&spec.name);
    let source = package.join(SOURCE_DIR);
    GitSource {
        url: spec.url.clone(),
        rev: resolved.rev.clone(),
        tag: None,
    }
    .fetch(&source)?;
    // A plugin without the file is installed as is: Ruvi reports it when it
    // loads plugins.
    let (mut binary, mut service) = (None, None);
    if source.join(MANIFEST_NAME).exists() {
        let file = PluginManifestFile::load(&source, &spec.name)?;
        binary = release::fetch_binary(
            spec,
            &file,
            resolved,
            locked,
            release_base,
            &source,
            staging.path(),
        )?;
        service = services::install(root, spec, &file, resolved, locked, release_base)?;
    }
    let manifest = PluginManifest {
        format: PLUGIN_FORMAT,
        name: spec.name.clone(),
        url: spec.url.clone(),
        rev: resolved.rev.clone(),
        version: resolved.version.clone(),
        binary,
        service,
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

#[cfg(test)]
#[path = "plugin_release_tests.rs"]
mod release_tests;
