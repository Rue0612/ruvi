//! The sites of the running plugins, kept as `config.toml` lists them
//! (decision 0057): saving the file applies them without a restart.

use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_core::site::{Site, blocked_sites_message, granted_sites};
use ruvi_protocols::site_filter::LiveSites;
use std::collections::{BTreeMap, BTreeSet};

use super::Externals;

/// The `[plugin.<name>]` tables of `config.toml`.
pub(crate) type PluginTables = BTreeMap<String, PluginSpec>;

/// What the sites of one plugin are built from.
#[derive(Debug)]
pub(super) struct Listed {
    /// The sites its manifest lists.
    requested: Vec<Site>,
    /// Shared with the plugin's filter.
    live: LiveSites,
}

/// What `spec` gives of the `requested` sites in the project at `root`, and
/// what to say about the rest.
pub(super) fn resolve(
    spec: &PluginSpec,
    requested: &[Site],
    root: Option<&ProjectRoot>,
) -> (BTreeSet<Site>, Option<String>) {
    let resolved = root.map_or_else(|| spec.resolved_global(), |r| spec.resolved_for_project(r));
    let table = spec.sites_table(root);
    let blocked = blocked_sites_message(&spec.name, requested, &resolved.sites, &table);
    // The site is listed already, so writing it again is not what helps.
    let limited = || {
        let root = root.filter(|root| spec.sites_limited(root, requested))?;
        Some(format!(
            "Plugin {} {}",
            spec.name,
            spec.limit_message(root)?
        ))
    };
    let blocked = blocked.map(|message| limited().unwrap_or(message));
    (granted_sites(requested, &resolved.sites), blocked)
}

/// The table of `name`; an empty one, which allows nothing, when `tables` has
/// none.
fn table_of(tables: &PluginTables, name: &str) -> PluginSpec {
    let spec = tables.get(name).cloned().unwrap_or_default();
    PluginSpec {
        name: name.to_owned(),
        ..spec
    }
}

impl Externals {
    /// The list for a plugin being registered, `None` when its manifest asks
    /// for no site. The tables of the last save count over `spec`.
    pub(super) fn list_sites(
        &mut self,
        spec: &PluginSpec,
        requested: &[Site],
        root: Option<&ProjectRoot>,
    ) -> Option<LiveSites> {
        if requested.is_empty() {
            return None;
        }
        let latest = self.site_tables.as_ref();
        let spec = latest.map_or_else(|| spec.clone(), |tables| table_of(tables, &spec.name));
        let (sites, blocked) = resolve(&spec, requested, root);
        let live = LiveSites::new(sites, blocked);
        let listed = Listed {
            requested: requested.to_vec(),
            live: live.clone(),
        };
        self.sites.insert(spec.name, listed);
        Some(live)
    }

    /// What the plugin `name` reaches right now.
    #[cfg(test)]
    pub(crate) fn reaches(&self, name: &str) -> Vec<String> {
        let listed = self.sites.get(name).into_iter();
        listed
            .flat_map(|l| l.live.allowed())
            .map(|site| site.to_string())
            .collect()
    }

    /// Applies the `sites` of the tables just read from `config.toml` to the
    /// plugins, running or not.
    pub(crate) fn set_sites(&mut self, tables: &PluginTables) {
        let root = self.project.as_ref();
        for (name, listed) in &self.sites {
            let spec = table_of(tables, name);
            let prev_blocked = listed.live.blocked();
            let (sites, blocked) = resolve(&spec, &listed.requested, root);
            let blocked_changed = blocked != prev_blocked;
            listed.live.set(sites, blocked);
            if blocked_changed {
                self.host.notify_sites_updated(name);
            }
        }
        self.site_tables = Some(tables.clone());
    }
}

/// Whether `a` and `b` allow the same sites to every plugin.
pub(crate) fn same_sites(a: &PluginTables, b: &PluginTables) -> bool {
    let listed = |tables: &PluginTables| {
        tables
            .iter()
            .map(|(name, spec)| {
                let projects: Vec<_> = spec
                    .projects
                    .iter()
                    .map(|p| (p.path.clone(), p.sites.clone()))
                    .collect();
                (name.clone(), spec.sites.clone(), projects)
            })
            .filter(|(_, sites, projects)| {
                !sites.is_empty() || projects.iter().any(|(_, sites)| sites.is_some())
            })
            .collect::<Vec<_>>()
    };
    listed(a) == listed(b)
}

/// `spec` without its `sites`: what still needs a restart to change.
pub(crate) fn without_sites(spec: &PluginSpec) -> PluginSpec {
    let mut spec = spec.clone();
    spec.sites.clear();
    for project in &mut spec.projects {
        project.sites = None;
    }
    spec.projects.retain(|p| {
        p.allow.is_some() || p.service.is_some() || p.env.is_some() || !p.config.is_empty()
    });
    spec
}
