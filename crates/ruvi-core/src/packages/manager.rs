//! The package manager: makes installed packages match `config.toml` and
//! `packages.lock`, cargo style.
//!
//! - **Declarative:** `config.toml` lists what should be installed
//!   (`[treesitter] ensure_installed`, `[servers] ensure_installed`), and
//!   [`Manager::sync`] installs what is missing.
//! - **Locked:** every install records its exact commit or release (with
//!   checksums) in `packages.lock`; sync installs those exact versions, and
//!   only [`Manager::update`] moves a package to the catalog's newer pin.
//! - **Atomic:** packages are built in a staging directory and swapped into
//!   place only when complete (see [`super::store`]); a failure never leaves
//!   a half-installed package.
//! - **Undoable:** the version an update or removal replaced is kept, and
//!   [`Manager::rollback`] swaps it back.
//! - **One at a time:** a [`Manager`] holds an exclusive file lock, so two
//!   Ruvi instances never change packages at once.

use std::fmt;
use std::fs::File;
use std::path::PathBuf;

use super::lock::Lockfile;
use super::plugins::{self, PluginSpec};
use super::servers::{
    ServerCatalog, ServerLocation, current_platform, install_server_pinned, locate_server,
    read_server_manifest, remove_server,
};
use super::{Catalog, PackageError, install_grammar_pinned, store};
use crate::treesitter::{GrammarManifest, PACKAGE_FORMAT, read_manifest};

/// The kinds of package Ruvi manages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A Tree-sitter grammar.
    Grammar,
    /// A language server.
    Server,
    /// An external plugin from a `[[plugin]]` entry (installed, never run, for now).
    Plugin,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Grammar => "grammar",
            Self::Server => "server",
            Self::Plugin => "plugin",
        })
    }
}

/// Where packages, the lockfile and the manager's file lock live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    /// Installed grammar packages.
    pub grammars: PathBuf,
    /// Installed language servers.
    pub servers: PathBuf,
    /// Installed external plugins.
    pub plugins: PathBuf,
    /// `packages.lock`.
    pub lock_file: PathBuf,
    /// File locked while a [`Manager`] is open.
    pub guard: PathBuf,
}

impl Dirs {
    const fn root(&self, kind: Kind) -> &PathBuf {
        match kind {
            Kind::Grammar => &self.grammars,
            Kind::Server => &self.servers,
            Kind::Plugin => &self.plugins,
        }
    }
}

/// What `config.toml` asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// `[treesitter] ensure_installed`.
    pub grammars: Vec<String>,
    /// `[treesitter] disabled`: never installed by a sync.
    pub disabled_grammars: Vec<String>,
    /// `[servers] ensure_installed`.
    pub servers: Vec<String>,
    /// `[[plugin]]` entries.
    pub plugins: Vec<PluginSpec>,
    /// `tools.extra_paths`: where to look for servers installed some other way.
    pub extra_paths: Vec<PathBuf>,
}

/// What happened to one package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Installed at this version.
    Installed(String),
    /// Moved from one version to another.
    Updated {
        /// Version before.
        from: String,
        /// Version now.
        to: String,
    },
    /// Already at the newest pinned version.
    UpToDate(String),
    /// Removed (kept as the previous version).
    Removed,
    /// Swapped back to the previous version (`None`: it was removed before,
    /// and now is not installed).
    RolledBack(Option<String>),
    /// A server that Ruvi did not install was found here, so nothing was installed.
    FoundInPath(PathBuf),
    /// Ruvi cannot install this server (no release or crate); the text tells
    /// the user how to install it themselves. A warning, not a failure.
    Missing(String),
    /// It failed; the installed version (if any) is unchanged.
    Failed(PackageError),
}

/// One package's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Package kind.
    pub kind: Kind,
    /// Package name.
    pub name: String,
    /// What happened.
    pub outcome: Outcome,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { kind, name, .. } = self;
        match &self.outcome {
            Outcome::Installed(v) => write!(f, "installed {kind} {name} {v}"),
            Outcome::Updated { from, to } => write!(f, "updated {kind} {name} {from} -> {to}"),
            Outcome::UpToDate(v) => write!(f, "{kind} {name} {v} is up to date"),
            Outcome::Removed => write!(
                f,
                "removed {kind} {name} (undo with --rollback-{kind} {name})"
            ),
            Outcome::RolledBack(Some(v)) => write!(f, "rolled back {kind} {name} to {v}"),
            Outcome::RolledBack(None) => {
                write!(f, "rolled back {kind} {name}: not installed now")
            }
            Outcome::FoundInPath(path) => {
                write!(f, "{kind} {name} found at {}", path.display())
            }
            Outcome::Missing(message) => write!(f, "{message}"),
            Outcome::Failed(err) => write!(f, "{kind} {name}: {err}"),
        }
    }
}

/// Everything one manager operation did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Per-package results, in the order they happened.
    pub changes: Vec<Change>,
}

impl Report {
    /// `true` when any package failed.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.changes
            .iter()
            .any(|c| matches!(c.outcome, Outcome::Failed(_)))
    }

    /// `true` when installed packages of `kind` changed (the editor reloads them).
    #[must_use]
    pub fn changed(&self, kind: Kind) -> bool {
        self.changes.iter().any(|c| {
            c.kind == kind
                && matches!(
                    c.outcome,
                    Outcome::Installed(_)
                        | Outcome::Updated { .. }
                        | Outcome::Removed
                        | Outcome::RolledBack(_)
                )
        })
    }

    /// Servers Ruvi could not install, with what to tell the user.
    pub fn missing(&self) -> impl Iterator<Item = &str> {
        self.changes.iter().filter_map(|c| match &c.outcome {
            Outcome::Missing(message) => Some(message.as_str()),
            _ => None,
        })
    }

    fn push(&mut self, kind: Kind, name: &str, outcome: Outcome) {
        self.changes.push(Change {
            kind,
            name: name.to_owned(),
            outcome,
        });
    }
}

/// Changes installed packages. Holds an exclusive lock until dropped.
pub struct Manager<'a> {
    dirs: &'a Dirs,
    grammars: &'a Catalog,
    servers: &'a ServerCatalog,
    platform: String,
    plugin_specs: Vec<PluginSpec>,
    guard: File,
}

impl fmt::Debug for Manager<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Manager").field("dirs", self.dirs).finish()
    }
}

impl Drop for Manager<'_> {
    /// Unlocks explicitly instead of relying on closing the file. `flock`
    /// locks belong to the open file description, so a child process forked
    /// by another thread (for example a `git` spawned by a parallel install)
    /// can hold a copy of the descriptor for a moment and keep the lock alive
    /// after this manager is gone, making the next `open` fail with `Busy`.
    fn drop(&mut self) {
        let _ = self.guard.unlock();
    }
}

impl<'a> Manager<'a> {
    /// Takes the package lock. With `wait = false` it fails with
    /// [`PackageError::Busy`] when another Ruvi holds it.
    ///
    /// # Errors
    /// [`PackageError::Busy`], or [`PackageError::Lock`] when the lock file
    /// cannot be created.
    pub fn open(
        dirs: &'a Dirs,
        grammars: &'a Catalog,
        servers: &'a ServerCatalog,
        wait: bool,
    ) -> Result<Self, PackageError> {
        Self::open_for(dirs, grammars, servers, wait, current_platform())
    }

    /// [`Manager::open`] for an explicit platform key (used by tests).
    ///
    /// # Errors
    /// See [`Manager::open`].
    pub fn open_for(
        dirs: &'a Dirs,
        grammars: &'a Catalog,
        servers: &'a ServerCatalog,
        wait: bool,
        platform: String,
    ) -> Result<Self, PackageError> {
        let lock_err =
            |e: std::io::Error| PackageError::Lock(format!("{}: {e}", dirs.guard.display()));
        if let Some(parent) = dirs.guard.parent() {
            std::fs::create_dir_all(parent).map_err(lock_err)?;
        }
        let guard = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&dirs.guard)
            .map_err(lock_err)?;
        if wait {
            guard.lock().map_err(lock_err)?;
        } else {
            guard.try_lock().map_err(|e| match e {
                std::fs::TryLockError::WouldBlock => PackageError::Busy,
                std::fs::TryLockError::Error(e) => lock_err(e),
            })?;
        }
        Ok(Self {
            dirs,
            grammars,
            servers,
            platform,
            plugin_specs: Vec::new(),
            guard,
        })
    }

    /// Sets the `[[plugin]]` entries that [`Manager::install`] and
    /// [`Manager::update`] use for [`Kind::Plugin`]: a plugin's version is
    /// the commit its entry names, so changing `rev` and updating moves it.
    #[must_use]
    pub fn with_plugins(mut self, specs: Vec<PluginSpec>) -> Self {
        self.plugin_specs = specs;
        self
    }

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
                        self.install_server(&name, Some(&lock), &mut report);
                    }
                }
                _ => self.install_server(&name, Some(&lock), &mut report),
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
                .or_else(|| lock.plugin(&name).map(locked_spec));
            if let Some(spec) = spec {
                self.install_plugin(&spec, &lock, false, &mut report);
            }
        }

        self.write_lock(&lock, &[])?;
        Ok(report)
    }

    /// Installs `names`, at their locked versions when `packages.lock` has
    /// them, else at the catalog's.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written.
    pub fn install(&self, kind: Kind, names: &[String]) -> Result<Report, PackageError> {
        let lock = Lockfile::read(&self.dirs.lock_file)?;
        let mut report = Report::default();
        for name in dedup(names.to_vec()) {
            match kind {
                Kind::Grammar => {
                    self.install_grammar(&name, Some(&lock), &mut report);
                }
                Kind::Server => self.install_server(&name, Some(&lock), &mut report),
                Kind::Plugin => self.install_named_plugin(&name, &lock, false, &mut report),
            }
        }
        self.write_lock(&lock, &[])?;
        Ok(report)
    }

    /// Moves installed packages `names` (`all` = every installed one of
    /// `kind`) to the catalog's pinned version and updates the lockfile.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written.
    pub fn update(&self, kind: Kind, names: &[String]) -> Result<Report, PackageError> {
        let lock = Lockfile::read(&self.dirs.lock_file)?;
        let names = if names.iter().any(|n| n == "all") {
            self.installed(kind)
        } else {
            dedup(names.to_vec())
        };
        let mut report = Report::default();
        let mut done: Vec<String> = Vec::new();
        for name in names {
            if done.contains(&name) {
                continue;
            }
            match kind {
                Kind::Grammar => {
                    let Some(m) = self.grammar_manifest(&name) else {
                        report.push(
                            kind,
                            &name,
                            Outcome::Failed(PackageError::NotInstalled(name.clone())),
                        );
                        continue;
                    };
                    let current = self.grammars.grammar(&name).is_some_and(|spec| {
                        m.format >= PACKAGE_FORMAT
                            && m.rev.as_deref() == Some(spec.git.rev.as_str())
                    });
                    if current {
                        let version = self.grammar_version(&m);
                        report.push(kind, &name, Outcome::UpToDate(version));
                    } else {
                        done.extend(self.install_grammar(&name, None, &mut report));
                    }
                }
                Kind::Server => {
                    let Some(m) = read_server_manifest(&self.dirs.servers, &name) else {
                        report.push(
                            kind,
                            &name,
                            Outcome::Failed(PackageError::NotInstalled(name.clone())),
                        );
                        continue;
                    };
                    let current = self.servers.get(&name).is_some_and(|spec| {
                        spec.version == m.version && (!m.download.is_empty() || m.cargo.is_some())
                    });
                    if current {
                        report.push(kind, &name, Outcome::UpToDate(m.version));
                    } else {
                        self.install_server(&name, None, &mut report);
                    }
                }
                Kind::Plugin => {
                    if self.plugin_manifest(&name).is_none() {
                        report.push(
                            kind,
                            &name,
                            Outcome::Failed(PackageError::NotInstalled(name.clone())),
                        );
                    } else {
                        self.install_named_plugin(&name, &lock, true, &mut report);
                    }
                }
            }
        }
        self.write_lock(&lock, &[])?;
        Ok(report)
    }

    /// Removes packages `names`. Each one is kept as the previous version,
    /// so [`Manager::rollback`] can bring it back, and leaves the lockfile.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written.
    pub fn remove(&self, kind: Kind, names: &[String]) -> Result<Report, PackageError> {
        let lock = Lockfile::read(&self.dirs.lock_file)?;
        let mut report = Report::default();
        let mut dropped = Vec::new();
        for name in dedup(names.to_vec()) {
            let removed = match kind {
                Kind::Grammar => {
                    if self.grammar_manifest(&name).is_some() {
                        store::remove(&self.dirs.grammars, &name).map_err(|e| {
                            PackageError::Install {
                                name: name.clone(),
                                message: e.to_string(),
                            }
                        })
                    } else {
                        Ok(false)
                    }
                }
                Kind::Server => remove_server(&self.dirs.servers, &name),
                Kind::Plugin => {
                    if self.plugin_manifest(&name).is_some() {
                        store::remove(&self.dirs.plugins, &name).map_err(|e| {
                            PackageError::Install {
                                name: name.clone(),
                                message: e.to_string(),
                            }
                        })
                    } else {
                        Ok(false)
                    }
                }
            };
            let outcome = match removed {
                Ok(true) => {
                    dropped.push((kind, name.clone()));
                    Outcome::Removed
                }
                Ok(false) => Outcome::Failed(PackageError::NotInstalled(name.clone())),
                Err(e) => Outcome::Failed(e),
            };
            report.push(kind, &name, outcome);
        }
        self.write_lock(&lock, &dropped)?;
        Ok(report)
    }

    /// Swaps packages `names` back to their previous version (undoing the
    /// last install, update or removal) and updates the lockfile. Running it
    /// again redoes the change.
    ///
    /// # Errors
    /// Only when `packages.lock` cannot be read or written.
    pub fn rollback(&self, kind: Kind, names: &[String]) -> Result<Report, PackageError> {
        let lock = Lockfile::read(&self.dirs.lock_file)?;
        let mut report = Report::default();
        let mut dropped = Vec::new();
        for name in dedup(names.to_vec()) {
            let outcome = if !valid_name(&name) {
                Outcome::Failed(PackageError::Unknown(name.clone()))
            } else {
                match store::restore_previous(self.dirs.root(kind), &name) {
                    Ok(true) => {
                        let version = self.installed_version(kind, &name);
                        if version.is_none() {
                            dropped.push((kind, name.clone()));
                        }
                        Outcome::RolledBack(version)
                    }
                    Ok(false) => Outcome::Failed(PackageError::NoPrevious(name.clone())),
                    Err(e) => Outcome::Failed(PackageError::Install {
                        name: name.clone(),
                        message: e.to_string(),
                    }),
                }
            };
            report.push(kind, &name, outcome);
        }
        self.write_lock(&lock, &dropped)?;
        Ok(report)
    }

    /// Names of installed packages of `kind`, sorted.
    #[must_use]
    pub fn installed(&self, kind: Kind) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.dirs.root(kind)) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| self.installed_version(kind, n).is_some())
            .collect();
        names.sort();
        names
    }

    /// The installed version of a package, as shown to the user.
    #[must_use]
    pub fn installed_version(&self, kind: Kind, name: &str) -> Option<String> {
        match kind {
            Kind::Grammar => self
                .grammar_manifest(name)
                .map(|m| self.grammar_version(&m)),
            Kind::Server => read_server_manifest(&self.dirs.servers, name).map(|m| m.version),
            Kind::Plugin => self
                .plugin_manifest(name)
                .map(|m| plugins::label(m.version.as_deref(), &m.rev)),
        }
    }

    fn plugin_manifest(&self, name: &str) -> Option<plugins::PluginManifest> {
        plugins::read_manifest(&self.dirs.plugins, name)
    }

    /// Installs a plugin from its `[[plugin]]` entry (or, without one, the lock).
    fn install_named_plugin(&self, name: &str, lock: &Lockfile, newest: bool, report: &mut Report) {
        let spec = self
            .plugin_specs
            .iter()
            .find(|p| p.name == name)
            .cloned()
            .or_else(|| lock.plugin(name).map(locked_spec));
        match spec {
            Some(spec) => self.install_plugin(&spec, lock, newest, report),
            None => report.push(
                Kind::Plugin,
                name,
                Outcome::Failed(PackageError::Unknown(name.to_owned())),
            ),
        }
    }

    /// Makes the installed plugin match `spec`. A plain install or sync
    /// keeps what is installed while it still satisfies the entry and the
    /// lock; only `newest` (update) moves to the newest matching release.
    fn install_plugin(
        &self,
        spec: &PluginSpec,
        lock: &Lockfile,
        newest: bool,
        report: &mut Report,
    ) {
        let installed = self.plugin_manifest(&spec.name);
        let locked = lock.plugin(&spec.name);
        let current = installed.as_ref().is_some_and(|m| {
            m.url == spec.url
                && match (&spec.rev, &spec.version) {
                    (Some(rev), _) => m.rev == *rev,
                    (None, Some(req)) => {
                        !newest
                            && m.version
                                .as_deref()
                                .is_some_and(|v| plugins::satisfies(req, v))
                            && locked.is_none_or(|l| {
                                l.url != spec.url
                                    || l.version
                                        .as_deref()
                                        .is_none_or(|v| !plugins::satisfies(req, v))
                                    || l.rev == m.rev
                            })
                    }
                    (None, None) => false,
                }
        });
        if let (Some(m), true) = (&installed, current) {
            report.push(
                Kind::Plugin,
                &spec.name,
                Outcome::UpToDate(plugins::label(m.version.as_deref(), &m.rev)),
            );
            return;
        }
        let from = installed
            .as_ref()
            .map(|m| plugins::label(m.version.as_deref(), &m.rev));
        let result = plugins::resolve(spec, locked, newest).and_then(|resolved| {
            if newest
                && installed
                    .as_ref()
                    .is_some_and(|m| m.url == spec.url && m.rev == resolved.rev)
            {
                return Ok(None);
            }
            plugins::install_plugin(&self.dirs.plugins, spec, &resolved).map(Some)
        });
        let outcome = match result {
            Ok(Some(m)) => installed_outcome(from, plugins::label(m.version.as_deref(), &m.rev)),
            Ok(None) => Outcome::UpToDate(from.unwrap_or_default()),
            Err(e) => Outcome::Failed(e),
        };
        report.push(Kind::Plugin, &spec.name, outcome);
    }

    fn grammar_manifest(&self, name: &str) -> Option<GrammarManifest> {
        if !valid_name(name) {
            return None;
        }
        read_manifest(&self.dirs.grammars.join(name))
            .ok()
            .filter(|m| m.name == name)
    }

    /// The catalog tag when the installed commit is the tagged one, else a
    /// short commit hash.
    fn grammar_version(&self, m: &GrammarManifest) -> String {
        let Some(rev) = m.rev.as_deref() else {
            return "unpinned".to_owned();
        };
        self.grammars
            .grammar(&m.name)
            .filter(|spec| spec.git.rev == rev)
            .and_then(|spec| spec.git.tag.clone())
            .unwrap_or_else(|| rev.chars().take(12).collect())
    }

    fn outdated_grammars(&self) -> Vec<String> {
        self.installed(Kind::Grammar)
            .into_iter()
            .filter(|name| self.grammars.grammar(name).is_some())
            .filter(|name| {
                self.grammar_manifest(name)
                    .is_some_and(|m| m.format < PACKAGE_FORMAT)
            })
            .collect()
    }

    /// Installs a grammar and its dependencies; returns the names built.
    fn install_grammar(
        &self,
        name: &str,
        lock: Option<&Lockfile>,
        report: &mut Report,
    ) -> Vec<String> {
        let before: Vec<(String, Option<String>)> = self
            .grammars
            .grammar_install_order(name)
            .map(|order| {
                order
                    .iter()
                    .map(|s| {
                        (
                            s.name.clone(),
                            self.installed_version(Kind::Grammar, &s.name),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        match install_grammar_pinned(self.grammars, &self.dirs.grammars, name, lock) {
            Ok(built) => {
                for built_name in &built {
                    let to = self
                        .installed_version(Kind::Grammar, built_name)
                        .unwrap_or_default();
                    let from = before
                        .iter()
                        .find(|(n, _)| n == built_name)
                        .and_then(|(_, v)| v.clone());
                    report.push(Kind::Grammar, built_name, installed_outcome(from, to));
                }
                built
            }
            Err(e) => {
                report.push(Kind::Grammar, name, Outcome::Failed(e));
                Vec::new()
            }
        }
    }

    fn install_server(&self, name: &str, lock: Option<&Lockfile>, report: &mut Report) {
        let from = self.installed_version(Kind::Server, name);
        let outcome = match install_server_pinned(
            self.servers,
            &self.dirs.servers,
            name,
            &self.platform,
            lock,
        ) {
            Ok(m) => installed_outcome(from, m.version),
            Err(PackageError::NotInstallable { message, .. }) => Outcome::Missing(message),
            Err(e) => Outcome::Failed(e),
        };
        report.push(Kind::Server, name, outcome);
    }

    fn write_lock(&self, old: &Lockfile, dropped: &[(Kind, String)]) -> Result<(), PackageError> {
        let new = old.refreshed(
            &self.dirs.grammars,
            &self.dirs.servers,
            &self.dirs.plugins,
            dropped,
        );
        // Do not create a lockfile for nothing.
        if new.is_empty() && !self.dirs.lock_file.exists() {
            return Ok(());
        }
        new.write(&self.dirs.lock_file)
    }
}

fn locked_spec(l: &super::lock::LockedPlugin) -> PluginSpec {
    PluginSpec {
        name: l.name.clone(),
        url: l.url.clone(),
        // A locked release is asked for exactly; the lock also checks its tag.
        version: l.version.as_ref().map(|v| format!("={v}")),
        rev: l.version.is_none().then(|| l.rev.clone()),
        allow: Vec::new(),
        env: Vec::new(),
        allow_unsandboxed: false,
    }
}

fn installed_outcome(from: Option<String>, to: String) -> Outcome {
    match from {
        Some(from) if from != to => Outcome::Updated { from, to },
        _ => Outcome::Installed(to),
    }
}

fn dedup(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
