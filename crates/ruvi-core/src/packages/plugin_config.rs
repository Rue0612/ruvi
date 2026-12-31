//! Per-project overrides and resolution for `[plugin.<name>]` tables.
//!
//! Global plugin settings and per-project overrides (`[[plugin.<name>.projects]]`)
//! live exclusively in the user's trusted `~/.config/ruvi/config.toml`
//! (decision 0013). Matching picks the override whose real path is the longest
//! prefix of the active project root. A link never brings permissions from
//! one project to another, because a plugin can have made it: an override that
//! has to do with one only takes permissions away (decision 0065).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{PluginSpec, ServiceSpec};
use crate::packages::PackageError;
use crate::packages::sidecars::sidecar_sites;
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
            if service.memory_mb.is_some() || service.cpu_cores.is_some() {
                return Err(bad(format!(
                    "projects.service can't have memory_mb or cpu_cores: they go in [plugin.{plugin_name}.service]"
                )));
            }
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
    /// Matches the `projects` override with the longest real path that is a
    /// prefix of the real folder of `project_root`. If an override matches:
    /// - `allow` replaces the global `allow` when `Some`;
    /// - `sites` replaces the global `sites` when `Some`;
    /// - `service` replaces the global `service` when both are `Some`, and an
    ///   `allow` without it removes the global one;
    /// - `env` replaces the global `env` when `Some`;
    /// - `config` keys are shallow-merged on top of the global `config` table.
    ///
    /// Overrides that a link leads to or from then only remove what they don't
    /// list themselves.
    #[must_use]
    pub fn resolved_for_project(&self, project_root: &ProjectRoot) -> ResolvedPluginSpec {
        let mut resolved = self.resolved_global();
        if !project_root.way_is_known() {
            return ResolvedPluginSpec {
                config: resolved.config,
                ..ResolvedPluginSpec::default()
            };
        }
        let Overrides { plain, limits } = self.overrides(project_root);
        if let Some(ov) = plain {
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
        for Limit { ov, .. } in limits {
            keep_listed(&mut resolved.allow, ov.allow.as_deref());
            keep_listed(&mut resolved.sites, ov.sites.as_deref());
            keep_listed(&mut resolved.env, ov.env.as_deref());
            match (&mut resolved.service, &ov.service) {
                (Some(given), Some(listed)) => {
                    keep_listed(&mut given.allow, Some(&listed.allow));
                }
                (given, None) if ov.allow.is_some() => *given = None,
                _ => {}
            }
        }
        resolved
    }

    /// What the entries of `projects` for folders inside the real folder
    /// `project` give, also of those that a link moved out of it.
    pub(in crate::packages) fn resolved_inside(
        &self,
        project: &Path,
    ) -> impl Iterator<Item = (ProjectRoot, ResolvedPluginSpec)> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let folders = self
            .projects
            .iter()
            .map(move |ov| override_folder(&ov.path, home.as_deref()))
            .filter(move |folder| {
                folder.real().starts_with(project) || folder.path().starts_with(project)
            });
        folders.map(|folder| {
            let given = self.resolved_for_project(&folder);
            (folder, given)
        })
    }

    /// What to tell the user, after the plugin's name, when a link takes
    /// permissions away in `project_root`.
    #[must_use]
    pub fn limit_message(&self, project_root: &ProjectRoot) -> Option<String> {
        if !project_root.way_is_known() {
            return Some("gets no permissions here: too many links lead to this project. Open it from its real folder".to_owned());
        }
        let limits = self.overrides(project_root).limits;
        let Limit { ov, why } = limits.first()?;
        let path = &ov.path;
        Some(match why {
            Why::Written(real) => format!(
                "gets no permissions from projects.path `{path}`, only its limits, because that path goes through a link to {}. If you made that link, write the real path: the limits hold only while the link is there",
                real.display()
            ),
            Why::Left => format!(
                "gets only permissions that projects.path `{path}` allows, and none of its options, because a link in that folder led here. To use this project's own permissions, open it from its real folder"
            ),
            Why::ByPlugin => format!(
                "gets nothing extra from projects.path `{path}`: a link in a plugin's folder led here. Open the project from its real folder"
            ),
        })
    }

    /// The sites that the sidecar tables under the key `sidecars` of its
    /// config list in `project_root`. An entry of `projects` replaces that
    /// key as it does any other, and one that only takes away keeps only the
    /// sites it lists too.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] when a list is not one of site names.
    pub(in crate::packages) fn sidecar_sites(
        &self,
        sidecars: &str,
        project_root: &ProjectRoot,
    ) -> Result<BTreeSet<Site>, PackageError> {
        let Overrides { plain, limits } = self.overrides(project_root);
        let own = plain.and_then(|ov| ov.config.get(sidecars));
        let mut sites = sidecar_sites(&self.name, own.or_else(|| self.config.get(sidecars)))?;
        for limit in limits {
            if let Some(tables) = limit.ov.config.get(sidecars) {
                let listed = sidecar_sites(&self.name, Some(tables))?;
                sites.retain(|site| listed.contains(site));
            }
        }
        Ok(sites)
    }

    /// Whether one of the `requested` sites is listed for `project_root`, but
    /// a link took it away, or the link of a plugin keeps the project's own
    /// entry from counting.
    #[must_use]
    pub fn sites_limited(&self, project_root: &ProjectRoot, requested: &[Site]) -> bool {
        let given = self.resolved_for_project(project_root).sites;
        let Overrides { plain, limits } = self.overrides(project_root);
        if !project_root.way_is_known() || (project_root.chosen_by_plugin() && !limits.is_empty()) {
            return true;
        }
        let own = plain.and_then(|ov| ov.sites.as_ref());
        let limits = limits.iter().filter_map(|limit| limit.ov.sites.as_ref());
        let listed: Vec<_> = limits
            .chain([own.unwrap_or(&self.sites)])
            .flatten()
            .collect();
        let lost = |site| !given.contains(site) && listed.contains(&site);
        requested.iter().any(lost)
    }

    /// The table of `config.toml` whose `sites` count in `project_root`.
    #[must_use]
    pub fn sites_table(&self, project_root: Option<&ProjectRoot>) -> String {
        let name = &self.name;
        match project_root.and_then(|root| self.overrides(root).plain) {
            Some(ov) if ov.sites.is_some() => {
                format!("[[plugin.{name}.projects]] with path = \"{}\"", ov.path)
            }
            _ => format!("[plugin.{name}]"),
        }
    }

    /// Where `config.toml` doesn't give the service all that is `requested` in
    /// `project_root`: a `projects` entry, or the plugin's own section.
    #[must_use]
    pub fn service_table(
        &self,
        project_root: &ProjectRoot,
        requested: &[Capability],
    ) -> ServiceTable {
        let name = &self.name;
        let own = || ServiceTable::Plugin(format!("[plugin.{name}.service]"));
        let entry = |ov: &PluginProjectOverride| {
            ServiceTable::Project(format!(
                "[[plugin.{name}.projects]] with path = \"{}\"",
                ov.path
            ))
        };
        let Some(service) = &self.service else {
            return own();
        };
        let lacks = |service: &ServiceSpec| requested.iter().any(|c| !service.allow.contains(c));
        let decides = |ov: &&PluginProjectOverride| ov.service.is_some() || ov.allow.is_some();
        let found = self.overrides(project_root);
        let mut limits = found.limits.iter().map(|limit| limit.ov).filter(decides);
        match found.plain.filter(decides) {
            Some(ov) if ov.service.as_ref().is_none_or(lacks) => entry(ov),
            None if lacks(service) => own(),
            _ => limits
                .find(|ov| ov.service.as_ref().is_none_or(lacks))
                .map_or_else(own, entry),
        }
    }

    /// The `projects` entries that count in `project_root`.
    fn overrides(&self, project_root: &ProjectRoot) -> Overrides<'_> {
        if self.projects.is_empty() {
            return Overrides::default();
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let entries = self.projects.iter().map(|ov| {
            let folder = override_folder(&ov.path, home.as_deref());
            Entry {
                ov,
                written: folder.path().to_path_buf(),
                real: folder.real().to_path_buf(),
                linked: !folder.links().is_empty(),
            }
        });
        let entries: Vec<_> = entries.collect();
        let project = project_root.real();
        let plain = Entry::longest_plain(&entries, project);
        let mut limits = Vec::new();
        for entry in entries.iter().filter(|e| e.linked && e.holds(project)) {
            limits.push(entry.limit(Why::Written(entry.real.clone())));
        }
        // The entries of the folders that the user came through count, too.
        for link in project_root.links() {
            let linked = entries.iter().filter(|e| e.linked && e.holds(link));
            let left = linked.chain(Entry::longest_plain(&entries, link));
            let left = left.filter(|entry| !entry.holds(project));
            limits.extend(left.map(|entry| entry.limit(Why::Left)));
        }
        let mut plain = plain.map(|entry| entry.ov);
        if project_root.chosen_by_plugin() {
            limits.extend(plain.take().map(|ov| Limit {
                ov,
                why: Why::ByPlugin,
            }));
        }
        Overrides { plain, limits }
    }
}

/// A `projects` entry and the folder it names.
struct Entry<'a> {
    ov: &'a PluginProjectOverride,
    /// As `config.toml` has it, from the real home folder.
    written: PathBuf,
    /// Where that leads now.
    real: PathBuf,
    /// Whether its path goes through a link.
    linked: bool,
}

impl<'a> Entry<'a> {
    fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.real) || path.starts_with(&self.written)
    }

    fn len(&self) -> usize {
        self.real.components().count()
    }

    fn limit(&self, why: Why) -> Limit<'a> {
        Limit { ov: self.ov, why }
    }

    /// The longest one without links that holds `path`.
    fn longest_plain<'b>(entries: &'b [Self], path: &Path) -> Option<&'b Self> {
        let holding = entries.iter().filter(|e| !e.linked && e.holds(path));
        holding.max_by_key(|entry| entry.len())
    }
}

/// The `projects` entries that count in one project.
#[derive(Default)]
struct Overrides<'a> {
    /// The one with the longest path, which replaces the global table.
    plain: Option<&'a PluginProjectOverride>,
    /// All count: none can hide what another one takes away.
    limits: Vec<Limit<'a>>,
}

/// An entry that only takes permissions away.
struct Limit<'a> {
    ov: &'a PluginProjectOverride,
    why: Why,
}

/// Why an entry is a [`Limit`].
enum Why {
    /// Its path goes through a link, to this folder.
    Written(PathBuf),
    /// A link in its folder led to the project.
    Left,
    /// It is the project's own, but a plugin's link led there.
    ByPlugin,
}

/// Removes from `given` what `listed` doesn't have, if it is set.
fn keep_listed<T: PartialEq>(given: &mut Vec<T>, listed: Option<&[T]>) {
    if let Some(listed) = listed {
        given.retain(|item| listed.contains(item));
    }
}

/// The folder that `raw` names. Links on the way to `home` don't count as
/// links: they are the system's.
fn override_folder(raw: &str, home: Option<&Path>) -> ProjectRoot {
    let path = expand_tilde(raw, home);
    let in_home = home.and_then(|home| {
        let below = path.strip_prefix(home).ok()?;
        Some(ProjectRoot::new(home).real().join(below))
    });
    ProjectRoot::new(in_home.as_deref().unwrap_or(&path))
}

/// Expands leading `~` or `~/...` against `home`.
pub(in crate::packages) fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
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

#[cfg(all(test, unix))]
#[path = "plugin_config_tests.rs"]
mod tests;
