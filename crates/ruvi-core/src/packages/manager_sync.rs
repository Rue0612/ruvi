//! Package sync (`Manager::sync` and `Manager::sync_with_progress`),
//! kept apart so `manager.rs` stays under the file-size limit.

use super::super::PackageError;
use super::super::lock::{LockedPlugin, Lockfile};
use super::super::servers::{ServerLocation, locate_server, read_server_manifest};
use super::{Kind, Manager, Outcome, Report, Wanted, dedup};
use crate::treesitter::PACKAGE_FORMAT;

/// Whether sync checks the maker's site for a newer version of an already
/// installed sidecar program (decision 0058).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramRefresh {
    /// Only install a program when it is missing on disk or its declaration
    /// changed. Used by background startup sync so warm starts stay fast and
    /// offline.
    IfMissing,
    /// Always check the maker for the newest signed version, even when one is
    /// already installed. Used by explicit `ruvi --sync` and plugin updates.
    Newest,
}

impl Manager<'_> {
    /// Installs what `wanted` and `packages.lock` list but is missing or at
    /// another version than the locked one, then updates the lockfile.
    ///
    /// Packages that are installed and not listed are left alone. One
    /// failing package does not stop the others.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written; package failures
    /// are in the report.
    pub fn sync(&self, wanted: &Wanted) -> Result<Report, PackageError> {
        self.sync_with_progress(wanted, ProgramRefresh::Newest, |_, _| {})
    }

    /// Like [`Manager::sync`], calling `on_progress` before each package it
    /// installs or updates. Already up-to-date packages do not trigger it.
    ///
    /// `refresh` controls whether already-installed sidecar programs check the
    /// maker's site for newer versions ([`ProgramRefresh::Newest`]) or stay at
    /// their installed version when valid on disk ([`ProgramRefresh::IfMissing`]).
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written; package failures
    /// are in the report.
    pub fn sync_with_progress(
        &self,
        wanted: &Wanted,
        refresh: ProgramRefresh,
        mut on_progress: impl FnMut(Kind, &str),
    ) -> Result<Report, PackageError> {
        let lock = Lockfile::read(&self.dirs.lock_file)?;
        let mut report = Report::default();

        let mut grammar_names: Vec<String> = wanted.grammars.clone();
        grammar_names.extend(lock.grammars.iter().map(|g| g.name.clone()));
        // Packages from an older Ruvi lack files (and pins) that installs add now.
        grammar_names.extend(self.outdated_grammars());
        grammar_names.retain(|n| !wanted.disabled_grammars.contains(n));
        let mut done: Vec<String> = Vec::new();
        for name in dedup(grammar_names) {
            if done.contains(&name) {
                continue;
            }
            let installed = self.grammar_manifest(&name);
            let needed = installed.as_ref().is_none_or(|m| {
                m.format < PACKAGE_FORMAT
                    || lock
                        .grammar(&name)
                        .is_some_and(|l| m.rev.as_deref() != Some(l.rev.as_str()))
            });
            if needed {
                on_progress(Kind::Grammar, &name);
                done.extend(self.install_grammar(&name, Some(&lock), &mut report));
            }
        }

        let mut server_names: Vec<String> = wanted.servers.clone();
        server_names.extend(lock.servers.iter().map(|s| s.name.clone()));
        for name in dedup(server_names) {
            let installed = read_server_manifest(&self.dirs.servers, &name);
            let locked = lock.server(&name);
            match (installed, locked) {
                (Some(m), Some(l)) if m.version == l.version => {}
                (Some(m), None) if !m.download.is_empty() || m.cargo.is_some() => {}
                (None, None) => {
                    let system = self.servers.get(&name).and_then(|spec| {
                        locate_server(spec, &self.dirs.servers, &wanted.extra_paths)
                    });
                    if let Some(ServerLocation::System(path)) = system {
                        report.push(Kind::Server, &name, Outcome::FoundInPath(path));
                    } else {
                        if self.has_build(&name) {
                            on_progress(Kind::Server, &name);
                        }
                        self.install_server(&name, Some(&lock), &mut report);
                    }
                }
                _ => {
                    on_progress(Kind::Server, &name);
                    self.install_server(&name, Some(&lock), &mut report);
                }
            }
        }

        // `config.toml` names the commit; a plugin only in the lockfile is
        // installed from the lock (a new machine with just the dotfiles).
        let mut plugin_names: Vec<String> = wanted.plugins.iter().map(|p| p.name.clone()).collect();
        plugin_names.extend(lock.plugins.iter().map(|p| p.name.clone()));
        for name in dedup(plugin_names) {
            let spec = wanted
                .plugins
                .iter()
                .find(|p| p.name == name)
                .cloned()
                .or_else(|| lock.plugin(&name).map(LockedPlugin::as_spec));
            if let Some(spec) = spec {
                self.install_plugin_and_sidecars(
                    &spec,
                    &lock,
                    false,
                    refresh,
                    &mut report,
                    &mut on_progress,
                );
            }
        }

        self.write_lock(&lock, &[])?;
        Ok(report)
    }

    /// Whether the catalog says how to install server `name` here. Without
    /// it, installing only gives the user the command to run.
    fn has_build(&self, name: &str) -> bool {
        self.servers
            .get(name)
            .is_some_and(|spec| spec.cargo.is_some() || spec.download.contains_key(&self.platform))
    }
}

#[cfg(test)]
#[path = "manager_sync_tests.rs"]
mod tests;
