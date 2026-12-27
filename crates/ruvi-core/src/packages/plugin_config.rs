//! Per-project overrides and resolution for `[plugin.<name>]` tables.
//!
//! Global plugin settings and per-project overrides (`[[plugin.<name>.projects]]`)
//! live exclusively in the user's trusted `~/.config/ruvi/config.toml`
//! (decision 0013). Matching picks the override whose normalized/canonical
//! path is the longest prefix of the active project root.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{PluginSpec, ServiceSpec};
use crate::packages::PackageError;
use crate::plugin_api::Capability;
use crate::plugin_env::valid_env_name;
use crate::sandbox::ProjectRoot;
use crate::site::Site;

/// Per-project override inside a `[plugin.<name>]` table (`[[plugin.<name>.projects]]`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PluginProjectOverride {
    /// Directory prefix (absolute path, or `~`/`~/...`).
    pub path: String,
    /// Replaces the plugin's global `allow` list when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<Capability>>,
    /// Replaces the plugin's global `sites` list when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sites: Option<Vec<Site>>,
    /// Replaces what the plugin's service gets, when the plugin's own table
    /// has a `service`: this can't add one. An override with an `allow` and
    /// no `service` turns the service off there, so that closing a folder to
    /// the plugin closes it to the service too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceSpec>,
    /// Replaces the plugin's global `env` list when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Vec<String>>,
    /// Keys shallow-merged over the plugin's global `config` table.
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub config: toml::Table,
}

/// Effective permissions, environment allow-list and config table of a
/// [`PluginSpec`] for a given project root.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedPluginSpec {
    /// Effective capabilities allowed by the user.
    pub allow: Vec<Capability>,
    /// Effective sites allowed by the user.
    pub sites: Vec<Site>,
    /// What its service gets, or `None` when it doesn't run.
    pub service: Option<ServiceSpec>,
    /// Effective environment variable names forwarded to the plugin.
    pub env: Vec<String>,
    /// Effective configuration table (global `config` shallow-merged with the
    /// matching project override).
    pub config: toml::Table,
}

/// The table that decides about a service in one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceTable {
    /// The plugin's own section.
    Plugin(String),
    /// An entry of its `projects`.
    Project(String),
}

impl ServiceTable {
    /// The line that gives the service `allow`, and where it goes.
    #[must_use]
    pub fn line(&self, allow: &[Capability]) -> String {
        let words: Vec<_> = allow.iter().map(|cap| format!("\"{cap}\"")).collect();
        let list = format!("allow = [{}]", words.join(", "));
        match self {
            Self::Plugin(table) => format!("`{list}` in {table}"),
            Self::Project(table) => format!("`service = {{ {list} }}` in {table}"),
        }
    }
}

impl PluginProjectOverride {
    /// Validates one per-project override entry.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] when `path` or any `env` entry is invalid.
    pub(super) fn validate(&self, plugin_name: &str) -> Result<(), PackageError> {
        let bad = |message: String| PackageError::Plugin {
            name: plugin_name.to_owned(),
            message,
        };
        if self.path.is_empty() || self.path.chars().any(char::is_control) {
            return Err(bad(
                "projects.path must be a non-empty path without control characters".to_owned(),
            ));
        }
        let tilde = self.path == "~" || self.path.starts_with("~/");
        if !tilde && !Path::new(&self.path).is_absolute() {
            return Err(bad(format!(
                "projects.path `{}` must be an absolute path or start with `~/`",
                self.path
            )));
        }
        if let Some(service) = &self.service {
            service.validate(plugin_name, "projects.service")?;
        }
        if let Some(env) = &self.env
            && let Some(name) = env.iter().find(|name| !valid_env_name(name))
        {
            return Err(bad(format!(
                "projects.env: `{name}` is not a variable name (ASCII letters, digits and `_`, not starting with a digit)"
            )));
        }
        Ok(())
    }
}

impl PluginSpec {
    /// Returns the global (non-project-overridden) view of this plugin spec.
    #[must_use]
    pub fn resolved_global(&self) -> ResolvedPluginSpec {
        ResolvedPluginSpec {
            allow: self.allow.clone(),
            sites: self.sites.clone(),
            service: self.service.clone(),
            env: self.env.clone(),
            config: self.config.clone(),
        }
    }

    /// Resolves `allow`, `sites`, `env` and `config` for `project_root`.
    ///
    /// Matches the `projects` override with the longest normalized/canonical
    /// path prefix of the real folder of `project_root`. If an override matches:
    /// - `allow` replaces the global `allow` when `Some`;
    /// - `sites` replaces the global `sites` when `Some`;
    /// - `service` replaces the global `service` when both are `Some`, and an
    ///   `allow` without it removes the global one;
    /// - `env` replaces the global `env` when `Some`;
    /// - `config` keys are shallow-merged on top of the global `config` table.
    #[must_use]
    pub fn resolved_for_project(&self, project_root: &ProjectRoot) -> ResolvedPluginSpec {
        let mut resolved = self.resolved_global();
        if let Some(ov) = self.project_override(project_root) {
            if let Some(allow) = &ov.allow {
                resolved.allow.clone_from(allow);
            }
            if let Some(sites) = &ov.sites {
                resolved.sites.clone_from(sites);
            }
            if resolved.service.is_some() && (ov.service.is_some() || ov.allow.is_some()) {
                resolved.service.clone_from(&ov.service);
            }
            if let Some(env) = &ov.env {
                resolved.env.clone_from(env);
            }
            for (k, v) in &ov.config {
                resolved.config.insert(k.clone(), v.clone());
            }
        }
        resolved
    }

    /// What the entries of `projects` for folders inside `project_root` give.
    pub(in crate::packages) fn resolved_inside(
        &self,
        project_root: &ProjectRoot,
    ) -> impl Iterator<Item = (ProjectRoot, ResolvedPluginSpec)> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let folders = self
            .projects
            .iter()
            .map(move |ov| normalize_path(&expand_tilde(&ov.path, home.as_deref())))
            .filter(|folder| folder.starts_with(project_root.real()));
        folders.map(|folder| {
            let folder = ProjectRoot::new(&folder);
            let given = self.resolved_for_project(&folder);
            (folder, given)
        })
    }

    /// The table of `config.toml` whose `sites` count in `project_root`.
    #[must_use]
    pub fn sites_table(&self, project_root: Option<&ProjectRoot>) -> String {
        let name = &self.name;
        match project_root.and_then(|root| self.project_override(root)) {
            Some(ov) if ov.sites.is_some() => {
                format!("[[plugin.{name}.projects]] with path = \"{}\"", ov.path)
            }
            _ => format!("[plugin.{name}]"),
        }
    }

    /// Where `config.toml` says what the service gets in `project_root`: the
    /// `projects` entry that decides there, or the plugin's own section.
    #[must_use]
    pub fn service_table(&self, project_root: &ProjectRoot) -> ServiceTable {
        let name = &self.name;
        let entry = self.project_override(project_root);
        match entry.filter(|ov| ov.service.is_some() || ov.allow.is_some()) {
            Some(ov) if self.service.is_some() => ServiceTable::Project(format!(
                "[[plugin.{name}.projects]] with path = \"{}\"",
                ov.path
            )),
            _ => ServiceTable::Plugin(format!("[plugin.{name}.service]")),
        }
    }

    /// The `projects` entry with the longest path prefix of `project_root`.
    fn project_override(&self, project_root: &ProjectRoot) -> Option<&PluginProjectOverride> {
        if self.projects.is_empty() {
            return None;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let root = project_root.real();
        self.projects
            .iter()
            .filter_map(|ov| {
                let prefix = normalize_path(&expand_tilde(&ov.path, home.as_deref()));
                root.starts_with(&prefix).then_some((
                    prefix.components().count(),
                    prefix.as_os_str().len(),
                    ov,
                ))
            })
            .max_by_key(|&(comps, len, _)| (comps, len))
            .map(|(_, _, ov)| ov)
    }
}

/// Expands leading `~` or `~/...` against `home`.
fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
    if let Some(home) = home {
        if raw == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = raw.strip_prefix("~/") {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Canonicalizes `path` when it exists on disk; otherwise resolves `.` and
/// `..` lexically so prefix comparisons work on non-existent test paths too.
fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                }
            }
            Component::Normal(seg) if seg == OsStr::new("") => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}
