//! A read-only snapshot of every known package and where it stands, for the
//! `:Packages` screen.
//!
//! Unlike [`super::manager::Manager`] this never takes the package lock, so
//! it can be read while another job (or another Ruvi) is changing packages.
//! It only reads manifests and checks `$PATH`; it never touches the network.

use std::path::{Path, PathBuf};

use super::manager::{Dirs, Kind};
use super::plugins::{self, PluginSpec};
use super::servers::{ServerCatalog, current_platform, installed_servers, locate_server};
use super::{Catalog, store};
use crate::treesitter::{PACKAGE_FORMAT, read_manifest};

/// Where one package stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Installed by Ruvi at the catalog's pinned version.
    Installed,
    /// Installed by Ruvi, but the catalog pins another version.
    Outdated,
    /// In the catalog and not installed.
    Available,
    /// A server that Ruvi did not install is already here; Ruvi uses it.
    InPath(PathBuf),
    /// In the catalog, but Ruvi has no build of it for this platform.
    Unsupported,
    /// Installed by Ruvi but not in the catalog (a stale or hand-made package).
    Unlisted,
}

/// One row of the package list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Grammar, server or plugin.
    pub kind: Kind,
    /// Package name.
    pub name: String,
    /// Where it stands.
    pub state: State,
    /// Installed version, as shown to the user.
    pub installed: Option<String>,
    /// The version the catalog pins, when the package is in the catalog.
    pub available: Option<String>,
    /// `true` when a previous version is kept, so a rollback is possible.
    pub previous: bool,
}

impl Entry {
    /// Where the package stands, in the words `:Packages` and the plugin
    /// API use (`installed`, `update available`, `not installed`,
    /// `found in PATH`, `no build for this platform`, `not in config`,
    /// `not in catalog`).
    #[must_use]
    pub const fn status_label(&self) -> &'static str {
        match (&self.state, self.kind) {
            (State::Installed, _) => "installed",
            (State::Outdated, _) => "update available",
            (State::Available, _) => "not installed",
            (State::InPath(_), _) => "found in PATH",
            (State::Unsupported, _) => "no build for this platform",
            (State::Unlisted, Kind::Plugin) => "not in config",
            (State::Unlisted, _) => "not in catalog",
        }
    }

    /// `true` when Ruvi itself has this package installed (so it can update,
    /// remove or roll it back).
    #[must_use]
    pub const fn is_installed(&self) -> bool {
        matches!(
            self.state,
            State::Installed | State::Outdated | State::Unlisted
        )
    }
}

/// A short, human-readable version for a pinned commit: the tag when `rev`
/// is the tagged commit, else the first 12 characters of the hash.
fn short_rev(rev: &str, tag: Option<&str>) -> String {
    tag.map_or_else(|| rev.chars().take(12).collect(), str::to_owned)
}

/// Lists every grammar and server in the catalogs, every `[plugins.<name>]` table,
/// and everything installed, servers first, then grammars, then plugins, each
/// group sorted by name.
///
/// `extra_paths` are searched (before `$PATH`) for servers that were
/// installed some other way.
#[must_use]
pub fn snapshot(
    dirs: &Dirs,
    grammars: &Catalog,
    servers: &ServerCatalog,
    plugin_specs: &[PluginSpec],
    extra_paths: &[PathBuf],
) -> Vec<Entry> {
    let mut out = server_entries(dirs, servers, extra_paths);
    out.extend(grammar_entries(dirs, grammars));
    out.extend(plugin_entries(dirs, plugin_specs));
    out
}

/// What a `[plugins.<name>]` table asks for, as shown next to the installed version:
/// the release requirement, or the short commit.
fn wanted_label(spec: &PluginSpec) -> String {
    match (&spec.version, &spec.rev) {
        (Some(req), _) => req.clone(),
        (None, Some(rev)) => plugins::short_rev(rev),
        (None, None) => String::new(),
    }
}

/// Plugins are judged offline: an installed plugin is current while it still
/// matches its `[plugins.<name>]` table (same repository, and a release that
/// satisfies `version` or the exact `rev`). It is outdated when the entry
/// changed and the install did not follow; `update` then fetches the newest
/// matching release. Newer releases are only looked up when updating.
fn plugin_entries(dirs: &Dirs, specs: &[PluginSpec]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for spec in specs {
        if out.iter().any(|e| e.name == spec.name) {
            continue;
        }
        let manifest = plugins::read_manifest(&dirs.plugins, &spec.name);
        let (state, installed) = match &manifest {
            None => (State::Available, None),
            Some(m) => {
                let matches = m.url == spec.url
                    && match (&spec.rev, &spec.version) {
                        (Some(rev), _) => m.rev == *rev,
                        (None, Some(req)) => m
                            .version
                            .as_deref()
                            .is_some_and(|v| plugins::satisfies(req, v)),
                        (None, None) => false,
                    };
                let state = if matches {
                    State::Installed
                } else {
                    State::Outdated
                };
                (state, Some(plugins::label(m.version.as_deref(), &m.rev)))
            }
        };
        out.push(Entry {
            kind: Kind::Plugin,
            name: spec.name.clone(),
            state,
            installed,
            available: Some(wanted_label(spec)),
            previous: store::has_previous(&dirs.plugins, &spec.name),
        });
    }
    for name in installed_names(&dirs.plugins) {
        if out.iter().any(|e| e.name == name) {
            continue;
        }
        if let Some(m) = plugins::read_manifest(&dirs.plugins, &name) {
            out.push(Entry {
                kind: Kind::Plugin,
                previous: store::has_previous(&dirs.plugins, &name),
                state: State::Unlisted,
                installed: Some(plugins::label(m.version.as_deref(), &m.rev)),
                available: None,
                name,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn server_entries(dirs: &Dirs, catalog: &ServerCatalog, extra_paths: &[PathBuf]) -> Vec<Entry> {
    let platform = current_platform();
    let installed = installed_servers(&dirs.servers);
    let mut out: Vec<Entry> = Vec::new();
    for spec in catalog.iter() {
        let manifest = installed.iter().find(|m| m.name == spec.name);
        let (state, version) = if let Some(m) = manifest {
            let current =
                spec.version == m.version && (!m.download.is_empty() || m.cargo.is_some());
            (
                if current {
                    State::Installed
                } else {
                    State::Outdated
                },
                Some(m.version.clone()),
            )
        } else if let Some(found) = locate_server(spec, &dirs.servers, extra_paths) {
            (State::InPath(found.path().to_path_buf()), None)
        } else if spec.installable_on(&platform) {
            (State::Available, None)
        } else {
            (State::Unsupported, None)
        };
        out.push(Entry {
            kind: Kind::Server,
            name: spec.name.clone(),
            state,
            installed: version,
            available: Some(spec.version.clone()),
            previous: store::has_previous(&dirs.servers, &spec.name),
        });
    }
    for m in &installed {
        if catalog.get(&m.name).is_none() {
            out.push(Entry {
                kind: Kind::Server,
                name: m.name.clone(),
                state: State::Unlisted,
                installed: Some(m.version.clone()),
                available: None,
                previous: store::has_previous(&dirs.servers, &m.name),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn installed_names(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| !n.starts_with('.'))
        .collect()
}

fn grammar_entries(dirs: &Dirs, catalog: &Catalog) -> Vec<Entry> {
    let mut names: Vec<String> = catalog
        .grammar_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    for name in installed_names(&dirs.grammars) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let spec = catalog.grammar(&name);
            let manifest = read_manifest(&dirs.grammars.join(&name))
                .ok()
                .filter(|m| m.name == name);
            if spec.is_none() && manifest.is_none() {
                return None;
            }
            let available = spec.map(|s| short_rev(&s.git.rev, s.git.tag.as_deref()));
            let (state, installed) = match (&manifest, spec) {
                (Some(m), spec) => {
                    let rev = m.rev.as_deref();
                    let version = match (rev, spec) {
                        (None, _) => "unpinned".to_owned(),
                        (Some(r), Some(s)) if s.git.rev == r => short_rev(r, s.git.tag.as_deref()),
                        (Some(r), _) => short_rev(r, None),
                    };
                    let state = match spec {
                        None => State::Unlisted,
                        Some(s)
                            if m.format >= PACKAGE_FORMAT && rev == Some(s.git.rev.as_str()) =>
                        {
                            State::Installed
                        }
                        Some(_) => State::Outdated,
                    };
                    (state, Some(version))
                }
                (None, _) => (State::Available, None),
            };
            Some(Entry {
                kind: Kind::Grammar,
                previous: store::has_previous(&dirs.grammars, &name),
                name,
                state,
                installed,
                available,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::servers::ServerCatalog;

    fn dirs(root: &Path) -> Dirs {
        Dirs {
            grammars: root.join("grammars"),
            plugins: root.join("plugins"),
            servers: root.join("servers"),
            lock_file: root.join("packages.lock"),
            guard: root.join("guard"),
        }
    }

    fn server_catalog() -> ServerCatalog {
        ServerCatalog::from_toml(
            r#"
            [[server]]
            name = "alpha"
            command = ["ruvi-test-no-such-alpha"]
            version = "2.0.0"
            [server.cargo]
            crate = "alpha"
            version = "2.0.0"

            [[server]]
            name = "beta"
            command = ["ruvi-test-no-such-beta"]
            version = "1.0.0"
            "#,
        )
        .unwrap()
    }

    fn write_server(dir: &Dirs, name: &str, version: &str) {
        let pkg = dir.servers.join(name);
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join(name), "").unwrap();
        std::fs::write(
            pkg.join("server.toml"),
            format!(
                "name = \"{name}\"\nversion = \"{version}\"\nbin = \"{name}\"\n\
                 [cargo]\ncrate = \"{name}\"\nversion = \"{version}\"\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn servers_are_available_unsupported_installed_or_outdated() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        let catalog = server_catalog();
        let found = |snap: &[Entry], n: &str| snap.iter().find(|e| e.name == n).unwrap().clone();

        let snap = snapshot(&d, &Catalog::default(), &catalog, &[], &[]);
        assert_eq!(found(&snap, "alpha").state, State::Available);
        assert_eq!(found(&snap, "beta").state, State::Unsupported);

        write_server(&d, "alpha", "1.0.0");
        let snap = snapshot(&d, &Catalog::default(), &catalog, &[], &[]);
        let alpha = found(&snap, "alpha");
        assert_eq!(alpha.state, State::Outdated);
        assert_eq!(alpha.installed.as_deref(), Some("1.0.0"));
        assert_eq!(alpha.available.as_deref(), Some("2.0.0"));

        write_server(&d, "alpha", "2.0.0");
        let snap = snapshot(&d, &Catalog::default(), &catalog, &[], &[]);
        assert_eq!(found(&snap, "alpha").state, State::Installed);
    }

    #[test]
    fn a_program_found_outside_ruvi_is_reported_with_its_path() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("ruvi-test-no-such-beta");
        std::fs::write(&exe, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let snap = snapshot(&d, &Catalog::default(), &server_catalog(), &[], &[bin]);
        let beta = snap.iter().find(|e| e.name == "beta").unwrap();
        assert_eq!(beta.state, State::InPath(exe));
        assert!(!beta.is_installed());
    }

    #[test]
    fn a_kept_previous_version_enables_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        std::fs::create_dir_all(store::prev_path(&d.servers, "alpha")).unwrap();
        let snap = snapshot(&d, &Catalog::default(), &server_catalog(), &[], &[]);
        let alpha = snap.iter().find(|e| e.name == "alpha").unwrap();
        assert!(alpha.previous);
        assert_eq!(alpha.state, State::Available);
    }

    #[test]
    fn grammars_follow_the_catalog_pin() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        let rev = "a".repeat(40);
        let catalog = Catalog::from_toml(&format!(
            "[[grammar]]\nname = \"toy\"\nurl = \"https://example.invalid/toy\"\nrev = \"{rev}\"\ntag = \"v1.2\"\n"
        ))
        .unwrap();
        let snap = snapshot(&d, &catalog, &ServerCatalog::default(), &[], &[]);
        let toy = &snap[0];
        assert_eq!((toy.name.as_str(), &toy.state), ("toy", &State::Available));
        assert_eq!(toy.available.as_deref(), Some("v1.2"));

        let pkg = d.grammars.join("toy");
        std::fs::create_dir_all(&pkg).unwrap();
        let manifest = |rev: &str, format: u32| {
            format!("name = \"toy\"\nformat = {format}\nrev = \"{rev}\"\n")
        };
        std::fs::write(pkg.join("grammar.toml"), manifest(&rev, PACKAGE_FORMAT)).unwrap();
        let snap = snapshot(&d, &catalog, &ServerCatalog::default(), &[], &[]);
        assert_eq!(snap[0].state, State::Installed);
        assert_eq!(snap[0].installed.as_deref(), Some("v1.2"));

        std::fs::write(
            pkg.join("grammar.toml"),
            manifest(&"b".repeat(40), PACKAGE_FORMAT),
        )
        .unwrap();
        let snap = snapshot(&d, &catalog, &ServerCatalog::default(), &[], &[]);
        assert_eq!(snap[0].state, State::Outdated);
        assert_eq!(snap[0].installed.as_deref(), Some("bbbbbbbbbbbb"));

        std::fs::write(pkg.join("grammar.toml"), manifest(&rev, 1)).unwrap();
        let snap = snapshot(&d, &catalog, &ServerCatalog::default(), &[], &[]);
        assert_eq!(snap[0].state, State::Outdated);
    }

    #[test]
    fn an_installed_package_missing_from_the_catalog_is_unlisted() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        let pkg = d.grammars.join("odd");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("grammar.toml"),
            format!("name = \"odd\"\nformat = {PACKAGE_FORMAT}\n"),
        )
        .unwrap();
        let snap = snapshot(&d, &Catalog::default(), &ServerCatalog::default(), &[], &[]);
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].state, State::Unlisted);
        assert!(snap[0].is_installed());
        assert_eq!(snap[0].installed.as_deref(), Some("unpinned"));
    }

    fn plugin_spec(version: &str) -> PluginSpec {
        PluginSpec {
            name: "toy".to_owned(),
            url: "https://example.invalid/toy".to_owned(),
            version: Some(version.to_owned()),
            rev: None,
            ..Default::default()
        }
    }

    fn write_plugin(d: &Dirs, version: &str) {
        let pkg = d.plugins.join("toy");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join(plugins::MANIFEST_FILE),
            format!(
                "format = 1\nname = \"toy\"\nurl = \"https://example.invalid/toy\"\n\
                 rev = \"{}\"\nversion = \"{version}\"\n",
                "c".repeat(40)
            ),
        )
        .unwrap();
    }

    fn plugin_snapshot(d: &Dirs, specs: &[PluginSpec]) -> Vec<Entry> {
        snapshot(
            d,
            &Catalog::default(),
            &ServerCatalog::default(),
            specs,
            &[],
        )
    }

    #[test]
    fn plugins_follow_their_config_entry_without_the_network() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        let specs = [plugin_spec("1.2")];

        let snap = plugin_snapshot(&d, &specs);
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].kind, Kind::Plugin);
        assert_eq!(snap[0].state, State::Available);
        assert_eq!(snap[0].available.as_deref(), Some("1.2"));

        write_plugin(&d, "1.4.0");
        let snap = plugin_snapshot(&d, &specs);
        assert_eq!(snap[0].state, State::Installed);
        assert_eq!(snap[0].installed.as_deref(), Some("1.4.0"));

        // The entry now asks for a release the install does not satisfy.
        let snap = plugin_snapshot(&d, &[plugin_spec("2")]);
        assert_eq!(snap[0].state, State::Outdated);
        assert!(snap[0].is_installed());

        // Another repository means a different plugin: reinstall.
        let mut moved = plugin_spec("1");
        moved.url = "https://example.invalid/other".to_owned();
        assert_eq!(plugin_snapshot(&d, &[moved])[0].state, State::Outdated);
    }

    #[test]
    fn a_rev_plugin_is_current_only_at_that_commit() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        let rev_spec = |c: &str| PluginSpec {
            version: None,
            rev: Some(c.repeat(40)),
            ..plugin_spec("1")
        };
        write_plugin(&d, "1.0.0");
        assert_eq!(
            plugin_snapshot(&d, &[rev_spec("c")])[0].state,
            State::Installed
        );
        let snap = plugin_snapshot(&d, &[rev_spec("d")]);
        assert_eq!(snap[0].state, State::Outdated);
        assert_eq!(snap[0].available.as_deref(), Some("dddddddddddd"));
    }

    #[test]
    fn an_installed_plugin_without_an_entry_is_unlisted() {
        let tmp = tempfile::tempdir().unwrap();
        let d = dirs(tmp.path());
        write_plugin(&d, "1.0.0");
        std::fs::create_dir_all(d.plugins.join(".staging-x")).unwrap();
        let snap = plugin_snapshot(&d, &[]);
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].state, State::Unlisted);
        assert_eq!(snap[0].installed.as_deref(), Some("1.0.0"));
    }
}
