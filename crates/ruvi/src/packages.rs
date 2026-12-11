//! Glue between the package manager ([`ruvi_core::packages::manager`]),
//! `config.toml`, the command line and the editor.
//!
//! `ruvi --sync` and the background sync after startup make the installed
//! grammars and language servers match `[treesitter] ensure_installed`,
//! `[servers] ensure_installed` and `packages.lock`, at the locked versions.

use std::io::Write;
use std::sync::mpsc;

use ruvi_core::packages::manager::{Dirs, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::{Catalog, PackageError, servers::ServerCatalog};

use crate::config::{RuviConfig, XdgPaths};

/// A package change requested on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Install at the locked (else catalog) version.
    Install,
    /// Move to the catalog's pinned version.
    Update,
    /// Remove, keeping it as the previous version.
    Remove,
    /// Swap back to the previous version.
    Rollback,
}

/// Where this user's packages, lockfile and package lock live.
#[must_use]
pub fn dirs(paths: &XdgPaths) -> Dirs {
    Dirs {
        grammars: paths.grammars_dir(),
        servers: paths.servers_dir(),
        lock_file: paths.lock_file(),
        guard: paths.packages_guard_file(),
    }
}

/// What `config.toml` asks to keep installed.
#[must_use]
pub fn wanted(config: &RuviConfig) -> Wanted {
    Wanted {
        grammars: config.treesitter.ensure_installed.clone(),
        disabled_grammars: config.treesitter.disabled.clone(),
        servers: config.servers.ensure_installed.clone(),
        extra_paths: Vec::new(),
    }
}

fn catalogs(paths: &XdgPaths, err: &mut dyn Write) -> (Catalog, ServerCatalog) {
    (
        crate::grammars::load_catalog(paths, err),
        crate::servers::load_catalog(paths, err),
    )
}

/// Prints a report: changes on `out`, failures on `err`, and `if_empty`
/// when nothing happened. Returns the exit code.
pub fn print_report(
    report: &Report,
    if_empty: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if report.changes.is_empty() {
        let _ = writeln!(out, "{if_empty}");
    }
    for change in &report.changes {
        if matches!(change.outcome, Outcome::Failed(_) | Outcome::Missing(_)) {
            let _ = writeln!(err, "ruvi: {change}");
        } else {
            let _ = writeln!(out, "{}", capitalize(&change.to_string()));
        }
    }
    i32::from(report.failed())
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn manager_error(e: &PackageError, err: &mut dyn Write) -> i32 {
    let _ = writeln!(err, "ruvi: {e}");
    1
}

/// `ruvi --sync`. Returns the exit code.
pub fn run_sync(
    paths: &XdgPaths,
    config: &RuviConfig,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let dirs = dirs(paths);
    let (grammars, servers) = catalogs(paths, err);
    let _ = writeln!(out, "Syncing packages with packages.lock...");
    let result = Manager::open(&dirs, &grammars, &servers, true)
        .and_then(|manager| manager.sync(&wanted(config)));
    match result {
        Ok(report) => print_report(
            &report,
            "Everything is installed and matches packages.lock",
            out,
            err,
        ),
        Err(e) => manager_error(&e, err),
    }
}

/// Runs one change on packages of `kind`. Returns the exit code.
pub fn run_op(
    kind: Kind,
    op: Op,
    names: &[String],
    paths: &XdgPaths,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let dirs = dirs(paths);
    let (grammars, servers) = catalogs(paths, err);
    let result = Manager::open(&dirs, &grammars, &servers, true).and_then(|m| match op {
        Op::Install => m.install(kind, names),
        Op::Update => m.update(kind, names),
        Op::Remove => m.remove(kind, names),
        Op::Rollback => m.rollback(kind, names),
    });
    match result {
        Ok(report) => print_report(&report, "Nothing to update", out, err),
        Err(e) => manager_error(&e, err),
    }
}

/// Syncs packages in the background after startup, so a new machine with
/// the user's `config.toml` and `packages.lock` gets the same packages.
/// Sends `on_grammars` when grammars changed, and `on_missing(message)` for a
/// server Ruvi cannot install (the message says how the user can). Skips
/// quietly when another Ruvi is already changing packages.
pub fn spawn_sync<E: Send + 'static>(
    paths: XdgPaths,
    config: &RuviConfig,
    tx: mpsc::SyncSender<E>,
    on_grammars: E,
    on_servers: E,
    on_missing: impl Fn(String) -> E + Send + 'static,
) {
    let wanted = wanted(config);
    // Everything that touches the disk or network runs off the main thread
    // so startup never waits on it.
    let _ = std::thread::Builder::new()
        .name("ruvi-packages".to_owned())
        .spawn(move || {
            let dirs = dirs(&paths);
            let (grammars, servers) = catalogs(&paths, &mut std::io::sink());
            let report = match Manager::open(&dirs, &grammars, &servers, false) {
                Ok(manager) => manager.sync(&wanted),
                Err(PackageError::Busy) => return,
                Err(e) => Err(e),
            };
            match report {
                Ok(report) => {
                    for change in &report.changes {
                        if matches!(change.outcome, Outcome::Failed(_) | Outcome::Missing(_)) {
                            tracing::warn!("{change}");
                        } else {
                            tracing::info!("{change}");
                        }
                    }
                    if let Some(message) = report.missing().next() {
                        let _ = tx.send(on_missing(message.to_owned()));
                    }
                    if report.changed(Kind::Grammar) {
                        let _ = tx.send(on_grammars);
                    }
                    if report.changed(Kind::Server) {
                        let _ = tx.send(on_servers);
                    }
                }
                Err(e) => tracing::warn!("package sync failed: {e}"),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wanted_comes_from_config() {
        let config = RuviConfig::default();
        let w = wanted(&config);
        assert_eq!(w.grammars, ["rust"]);
        assert_eq!(w.servers, ["rust_analyzer"]);
    }

    #[test]
    fn sync_with_nothing_wanted_writes_no_lockfile() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let mut config = RuviConfig::default();
        config.treesitter.ensure_installed.clear();
        config.servers.ensure_installed.clear();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_sync(&paths, &config, &mut out, &mut err), 0);
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("Everything is installed"), "{out}");
        assert!(!paths.lock_file().exists());
    }

    #[test]
    fn failures_are_reported_with_a_nonzero_exit_code() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_op(
            Kind::Server,
            Op::Rollback,
            &["taplo".to_owned()],
            &paths,
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains("no previous version"), "{err}");
    }
}
