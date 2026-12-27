//! The permissioned bridge from external plugins to the package manager:
//! `packages/list` and `packages/run` (see `:help plugin-api`).
//!
//! A plugin that was granted `packages-read` can list every grammar, server
//! and plugin with where it stands. One that was granted `packages-write` can
//! install, update, remove and roll back packages. Both go through the same
//! [`Manager`] and [`status::snapshot`] as `:packages` and the command line, so
//! a plugin gets the same guarantees: the lockfile, checksums, atomic installs,
//! the `.prev` copy for rollback, and the lock that lets one Ruvi change
//! packages at a time. Plugins can only install what the catalogs and
//! `[plugin.<name>]` tables of `config.toml` already name; they cannot add a new
//! download source.
//!
//! The editor thread never waits: reading and changing packages runs on a
//! worker thread that answers the plugin when it is done. Removing anything,
//! and every operation on a plugin, first asks the user ([`PackageBridge::take_dialog`],
//! [`PackageBridge::answer_dialog`]); a plugin cannot answer for them.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::packages::manager::{Dirs, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::servers::ServerCatalog;
use ruvi_core::packages::status::{self, Entry};
use ruvi_core::packages::{Catalog, PackageError};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    PERMISSION_DENIED, PackageChange, PackageInfo, PackageKind, PackageOp, PackagesListResult,
    PackagesRunParams, PackagesRunResult, methods,
};
use ruvi_protocols::plugin_host::HostCall;
use serde_json::Value;

use super::confirm::{build_prefixed_title, sanitize_line};
use super::{invalid, to_value};
use crate::config::XdgPaths;
use crate::service::Services;

/// Index of "Deny" in the package confirmation dialog; cancelling picks it.
pub const DENY_CHOICE: usize = 0;
/// Index of "Allow" in the package confirmation dialog.
pub const ALLOW_CHOICE: usize = 1;
/// Title suffix for package confirmation dialogs.
const CONFIRM_TITLE: &str = "Allow package change?";

/// Most package names one `packages/run` call may carry.
pub const MAX_NAMES_PER_RUN: usize = 64;
/// Longest package name a plugin may send, in bytes.
const MAX_NAME_LEN: usize = 64;
/// Name of the worker threads.
const WORKER_THREAD: &str = "ruvi-plugin-packages";

/// Called after a run changed packages of one kind, so the editor reloads
/// them (new grammars, new servers).
pub type OnChanged = Arc<dyn Fn(Kind) + Send + Sync>;

/// A `packages/run` that waits for the user's answer.
struct Asked {
    call: HostCall,
    params: PackagesRunParams,
}

/// Serves `packages/list` and `packages/run` for the plugins.
pub struct PackageBridge {
    paths: XdgPaths,
    dirs: Dirs,
    wanted: Wanted,
    wake: Arc<dyn Fn() + Send + Sync>,
    on_changed: OnChanged,
    /// Runs waiting for the user's answer; the first one is on the screen.
    asking: VecDeque<Asked>,
    /// The first of `asking` was shown to the user.
    shown: bool,
    /// A run is in progress: only one at a time.
    running: Arc<AtomicBool>,
}

impl fmt::Debug for PackageBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PackageBridge")
            .field("asking", &self.asking.len())
            .field("running", &self.running.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl PackageBridge {
    /// A bridge over this user's packages. Nothing is read until a plugin
    /// calls it.
    #[must_use]
    pub fn new(
        paths: XdgPaths,
        wanted: Wanted,
        wake: Arc<dyn Fn() + Send + Sync>,
        on_changed: OnChanged,
    ) -> Self {
        Self {
            dirs: crate::packages::dirs(&paths),
            paths,
            wanted,
            wake,
            on_changed,
            asking: VecDeque::new(),
            shown: false,
            running: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Answers `call` when it is one of the `packages/*` methods; gives it
    /// back otherwise.
    pub fn serve(&mut self, call: HostCall) -> Option<HostCall> {
        match call.method.as_str() {
            methods::PACKAGES_LIST => self.list(call),
            methods::PACKAGES_RUN => self.run(call),
            _ => return Some(call),
        }
        None
    }

    fn list(&self, call: HostCall) {
        let (paths, dirs, wanted) = (self.paths.clone(), self.dirs.clone(), self.wanted.clone());
        let wake = Arc::clone(&self.wake);
        spawn(move || {
            let packages = snapshot(&paths, &dirs, &wanted)
                .iter()
                .map(package_info)
                .collect();
            call.respond(Ok(to_value(&PackagesListResult { packages })));
            wake();
        });
    }

    fn run(&mut self, call: HostCall) {
        let params = match parse_run_params(&call.params) {
            Ok(params) => params,
            Err(error) => return call.respond(Err(error)),
        };
        if needs_confirmation(&params) {
            self.asking.push_back(Asked { call, params });
            (self.wake)();
        } else {
            self.start(call, params);
        }
    }

    /// Runs the change on a worker thread and answers when it ends. `false`
    /// when it did not start (the plugin got the reason).
    fn start(&self, call: HostCall, params: PackagesRunParams) -> bool {
        if self.running.swap(true, Ordering::AcqRel) {
            call.respond(Err(ResponseError::new(
                error_codes::REQUEST_FAILED,
                "Ruvi is already changing packages for a plugin. Try again when it ends.",
            )));
            return false;
        }
        let busy = Busy(Arc::clone(&self.running));
        let (paths, dirs, wanted) = (self.paths.clone(), self.dirs.clone(), self.wanted.clone());
        let (wake, on_changed) = (Arc::clone(&self.wake), Arc::clone(&self.on_changed));
        // If no thread can start, the call is dropped (the plugin gets an
        // internal error) and `busy` clears the flag.
        spawn(move || {
            let result = execute(&paths, &dirs, &wanted, &params);
            drop(busy);
            match result {
                Ok(report) => {
                    for kind in [Kind::Server, Kind::Grammar, Kind::Plugin] {
                        if report.changed(kind) {
                            on_changed(kind);
                        }
                    }
                    call.respond(Ok(to_value(&run_result(&report))));
                }
                Err(error) => call.respond(Err(run_error(&error))),
            }
            wake();
        })
    }

    /// The confirmation dialog to show the user now, once; `None` when nothing
    /// is new. The caller opens it only when no other dialog is on the screen.
    pub fn take_dialog(&mut self) -> Option<DialogSnapshot> {
        if self.shown {
            return None;
        }
        let asked = self.asking.front()?;
        self.shown = true;
        Some(confirm_dialog(&asked.call.plugin, &asked.params))
    }

    /// Applies the user's answer to the active package confirmation dialog.
    /// Returns the status message to display, or `None` when no question is active.
    pub fn answer_dialog(&mut self, allow: bool) -> Option<String> {
        if !self.shown {
            return None;
        }
        let Asked { call, params } = self.asking.pop_front()?;
        self.shown = false;
        let plugin = sanitize_line(&call.plugin);
        if !allow {
            call.respond(Err(ResponseError::new(
                PERMISSION_DENIED,
                "the user declined the package change",
            )));
            return Some(format!("Plugin {plugin}: package change declined"));
        }
        Some(if self.start(call, params) {
            format!("Plugin {plugin}: changing packages...")
        } else {
            format!("Plugin {plugin}: Ruvi is already changing packages; try again")
        })
    }
}

/// Clears the "a run is in progress" flag when dropped, also if the worker
/// panics.
struct Busy(Arc<AtomicBool>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Runs `work` on a named thread. `false` when no thread could start; `work`
/// (and what it owns) is dropped then.
fn spawn(work: impl FnOnce() + Send + 'static) -> bool {
    thread::Builder::new()
        .name(WORKER_THREAD.to_owned())
        .spawn(work)
        .is_ok()
}

/// Reads and checks the parameters of `packages/run`.
fn parse_run_params(params: &Value) -> Result<PackagesRunParams, ResponseError> {
    let params: PackagesRunParams =
        serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
    if params.names.is_empty() {
        return Err(invalid("`names` is empty"));
    }
    if params.names.len() > MAX_NAMES_PER_RUN {
        return Err(invalid(format!(
            "`names` has more than {MAX_NAMES_PER_RUN} entries"
        )));
    }
    if let Some(bad) = params.names.iter().find(|n| !valid_name(n)) {
        return Err(invalid(format!(
            "`{}` is not a package name (letters, digits, `.`, `_` and `-`, at most {MAX_NAME_LEN} bytes)",
            bad.escape_debug()
        )));
    }
    Ok(params)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Removing anything, and any change to a plugin (which is code that runs),
/// needs the user's yes.
const fn needs_confirmation(params: &PackagesRunParams) -> bool {
    matches!(params.op, PackageOp::Remove) || matches!(params.kind, PackageKind::Plugin)
}

fn confirm_dialog(plugin: &str, params: &PackagesRunParams) -> DialogSnapshot {
    let verb = match params.op {
        PackageOp::Install => "install",
        PackageOp::Update => "update",
        PackageOp::Remove => "remove",
        PackageOp::Rollback => "roll back",
    };
    let safe_plugin = sanitize_line(plugin);
    let header = format!(
        "Plugin {safe_plugin} wants to {verb} {}:",
        kind(params.kind)
    );
    let names = params.names.join(", ");
    DialogSnapshot::new(
        build_prefixed_title(plugin, CONFIRM_TITLE),
        vec![header, names],
        vec![
            DialogChoice::new("Deny", Some('n')),
            // No key says yes to a removal: it takes `j` and `<CR>`.
            if matches!(params.op, PackageOp::Remove) {
                DialogChoice::new("Allow", None)
            } else {
                DialogChoice::approve("Allow")
            },
        ],
        DENY_CHOICE,
    )
}

const fn kind(kind: PackageKind) -> &'static str {
    match kind {
        PackageKind::Grammar => "grammar",
        PackageKind::Server => "server",
        PackageKind::Plugin => "plugin",
    }
}

const fn manager_kind(kind: PackageKind) -> Kind {
    match kind {
        PackageKind::Grammar => Kind::Grammar,
        PackageKind::Server => Kind::Server,
        PackageKind::Plugin => Kind::Plugin,
    }
}

const fn wire_kind(kind: Kind) -> PackageKind {
    match kind {
        Kind::Grammar => PackageKind::Grammar,
        Kind::Server => PackageKind::Server,
        Kind::Plugin => PackageKind::Plugin,
    }
}

fn catalogs(paths: &XdgPaths) -> (Catalog, ServerCatalog) {
    let mut sink = std::io::sink();
    (
        crate::grammars::load_catalog(paths, &mut sink),
        crate::servers::load_catalog(paths, &mut sink),
    )
}

/// What `:packages` shows, read from disk.
fn snapshot(paths: &XdgPaths, dirs: &Dirs, wanted: &Wanted) -> Vec<Entry> {
    let (grammars, servers) = catalogs(paths);
    status::snapshot(
        dirs,
        &grammars,
        &servers,
        &wanted.plugins,
        &wanted.extra_paths,
    )
}

fn package_info(entry: &Entry) -> PackageInfo {
    PackageInfo {
        kind: wire_kind(entry.kind),
        name: entry.name.clone(),
        status: entry.status_label().to_owned(),
        installed: entry.installed.clone(),
        wanted: entry.available.clone(),
    }
}

/// Does the change, holding the package lock (never waiting for it).
fn execute(
    paths: &XdgPaths,
    dirs: &Dirs,
    wanted: &Wanted,
    params: &PackagesRunParams,
) -> Result<Report, PackageError> {
    let (grammars, servers) = catalogs(paths);
    let manager =
        Manager::open(dirs, &grammars, &servers, false)?.with_plugins(wanted.plugins.clone());
    let kind = manager_kind(params.kind);
    match params.op {
        PackageOp::Install => manager.install(kind, &params.names),
        PackageOp::Update => manager.update(kind, &params.names),
        PackageOp::Remove => {
            Services::new(paths.clone()).remove(&manager, kind, &params.names, &wanted.plugins)
        }
        PackageOp::Rollback => manager.rollback(kind, &params.names),
    }
}

fn run_result(report: &Report) -> PackagesRunResult {
    let changes = report
        .changes
        .iter()
        .map(|change| PackageChange {
            name: change.name.clone(),
            ok: !matches!(change.outcome, Outcome::Failed(_) | Outcome::Missing(_)),
            message: change.to_string(),
        })
        .collect();
    PackagesRunResult { changes }
}

fn run_error(error: &PackageError) -> ResponseError {
    ResponseError::new(error_codes::REQUEST_FAILED, error.to_string())
}

#[cfg(test)]
#[path = "packages_unit_tests.rs"]
mod tests;
