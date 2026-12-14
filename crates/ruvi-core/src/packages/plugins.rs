//! External plugins: optional integrations (an AI harness, say) that the user
//! declares in `config.toml` as `[[plugin]]`.
//!
//! Plugins are versioned by **releases**, the way cargo versions crates:
//! `version = "1.2"` is a semver requirement (`^1.2`) resolved against the
//! repository's release tags (`v1.2.3` or `1.2.3`). The resolved version and
//! its full commit hash go into `packages.lock`; later installs use the locked
//! commit and refuse a tag that has since moved to another commit. Only
//! `--update-plugin` moves to a newer matching release. `rev` (a full commit
//! hash) is an escape hatch for repositories without release tags.
//!
//! Installing a plugin only **fetches its source** and checks the commit hash.
//! Nothing from the plugin is built or run: running plugins needs the RPC and
//! sandbox layers (T7.1/T7.2). Plugins use the same atomic store, `.prev`
//! rollback and `packages.lock` as every other package.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use super::{GitSource, PackageError, store};
use crate::plugin_api::Capability;
use crate::plugin_env::valid_env_name;

#[path = "plugin_config.rs"]
mod project_config;
pub use project_config::{PluginProjectOverride, ResolvedPluginSpec};

/// Name of the manifest Ruvi writes next to a plugin's source.
pub const MANIFEST_FILE: &str = "installed.toml";
/// Directory, inside a plugin package, that holds the checked-out source.
pub const SOURCE_DIR: &str = "source";
/// Current plugin package format.
pub const PLUGIN_FORMAT: u32 = 1;

/// A `[[plugin]]` entry: where a plugin comes from and which release.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PluginSpec {
    /// Plugin name: ASCII letters, digits, `_` and `-`.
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
    /// Names of environment variables passed to the plugin on top of the
    /// basic ones (`env = ["ANTHROPIC_API_KEY"]`). Values come from Ruvi's
    /// own environment, never from the config. Empty by default
    /// (`:help plugin-env`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// Lets the plugin run on a system where Ruvi has no plugin sandbox.
    /// Needed on native Windows, where a plugin does not start without it;
    /// elsewhere it changes nothing. `false` by default (decision 0006,
    /// `:help plugin-sandbox`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_unsandboxed: bool,
    /// Plugin-specific configuration passed to the plugin on `initialize`
    /// as a JSON object (`{}` when empty).
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub config: toml::Table,
    /// Per-project overrides of `allow`, `env` and `config`
    /// (`[[plugin.projects]]`, decision 0013).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<PluginProjectOverride>,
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
}

/// The release and commit a [`PluginSpec`] resolved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Release version (`None` for a `rev` entry).
    pub version: Option<String>,
    /// Full commit hash.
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
        if let Some(name) = self.env.iter().find(|name| !valid_env_name(name)) {
            return Err(bad(&format!(
                "env: `{name}` is not a variable name (ASCII letters, digits and `_`, not starting with a digit)"
            )));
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

/// Release tags of the repository at `url`: version to full commit hash.
/// Annotated tags are resolved to the commit they point at. Tags that are not
/// semver (`v1.2.3` or `1.2.3`) are ignored.
///
/// # Errors
/// [`PackageError::Git`] when `git ls-remote` fails.
pub fn list_releases(url: &str) -> Result<BTreeMap<Version, String>, PackageError> {
    let git_err = |message: String| PackageError::Git {
        url: url.to_owned(),
        message,
    };
    let output = Command::new("git")
        .args(["ls-remote", "--tags", "--", url])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| git_err(format!("could not run git: {e}")))?;
    if !output.status.success() {
        return Err(git_err(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(parse_releases(&String::from_utf8_lossy(&output.stdout)))
}

fn parse_releases(ls_remote: &str) -> BTreeMap<Version, String> {
    let mut direct: BTreeMap<Version, String> = BTreeMap::new();
    let mut peeled: BTreeMap<Version, String> = BTreeMap::new();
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
        map.insert(version, hash.to_ascii_lowercase());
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
        if let Ok(v) = Version::parse(version)
            && let Some(now) = releases.get(&v)
            && !now.eq_ignore_ascii_case(&l.rev)
        {
            return Err(fail(format!(
                "release {version} now points to commit {} but packages.lock has {}; \
                 the tag was moved. Refusing to install. If you trust the change, run \
                 `ruvi --update-plugin {}` or remove the plugin from packages.lock",
                short_rev(now),
                short_rev(&l.rev),
                spec.name
            )));
        }
        return Ok(Resolved {
            version: Some(version.to_owned()),
            rev: l.rev.clone(),
        });
    }
    releases
        .iter()
        .rev()
        .find(|(v, _)| req.matches(v))
        .map(|(v, rev)| Resolved {
            version: Some(v.to_string()),
            rev: rev.clone(),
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

/// Fetches the commit `resolved` for `spec` into a staging directory and swaps
/// it into `<root>/<name>`. Runs no code from the plugin.
///
/// # Errors
/// An invalid entry, a failed fetch, or a commit that is not the pinned one.
/// The installed version, if any, is unchanged on failure.
pub fn install_plugin(
    root: &Path,
    spec: &PluginSpec,
    resolved: &Resolved,
) -> Result<PluginManifest, PackageError> {
    spec.validate()?;
    let fail = |e: std::io::Error| PackageError::Install {
        name: spec.name.clone(),
        message: e.to_string(),
    };
    let staging = store::staging_dir(root).map_err(fail)?;
    let package = staging.path().join(&spec.name);
    GitSource {
        url: spec.url.clone(),
        rev: resolved.rev.clone(),
        tag: None,
    }
    .fetch(&package.join(SOURCE_DIR))?;
    let manifest = PluginManifest {
        format: PLUGIN_FORMAT,
        name: spec.name.clone(),
        url: spec.url.clone(),
        rev: resolved.rev.clone(),
        version: resolved.version.clone(),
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
