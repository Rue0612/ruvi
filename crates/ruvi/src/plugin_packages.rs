//! The permissioned bridge from external plugins to the package manager:
//! `packages/list` and `packages/run` (see `:help plugin-api`).
//!
//! A plugin that was granted `packages-read` can list every grammar, server
//! and plugin with where it stands. One that was granted `packages-write` can
//! install, update, remove and roll back packages. Both go through the same
//! [`Manager`] and [`status::snapshot`] as `:Packages` and the command line, so
//! a plugin gets the same guarantees: the lockfile, checksums, atomic installs,
//! the `.prev` copy for rollback, and the lock that lets one Ruvi change
//! packages at a time. Plugins can only install what the catalogs and
//! `[[plugin]]` entries of `config.toml` already name; they cannot add a new
//! download source.
//!
//! The editor thread never waits: reading and changing packages runs on a
//! worker thread that answers the plugin when it is done. Removing anything,
//! and every operation on a plugin, first asks the user ([`PackageBridge::take_prompt`],
//! [`PackageBridge::prompt_key`]); a plugin cannot answer for them.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use ruvi_core::packages::manager::{Dirs, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::status::{self, Entry};
use ruvi_core::packages::PackageError;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    PackageChange, PackageInfo, PackageKind, PackageOp, PackagesListResult, PackagesRunParams,
    PackagesRunResult, methods,
};
use ruvi_protocols::plugin_host::HostCall;
use serde_json::Value;

use crate::config::XdgPaths;

/// Most package names one `packages/run` call may carry.
pub const MAX_NAMES_PER_RUN: usize = 64;
/// Longest package name a plugin may send, in bytes.
const MAX_NAME_LEN: usize = 64;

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
        let (dirs, wanted, paths) = (self.dirs.clone(), self.wanted.clone(), self.paths.clone());
        let wake = Arc::clone(&self.wake);
        spawn_or_fail(call, move |call| {
            let entries = snapshot(&paths, &dirs, &wanted);
            let packages = entries.iter().map(package_info).collect();
            call.respond(to_value(&PackagesListResult { packages }));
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

    /// Runs the change on a worker thread and answers when it ends.
    fn start(&self, call: HostCall, params: PackagesRunParams) {
        if self.running.swap(true, Ordering::AcqRel) {
            return call.respond(Err(ResponseError::new(
                error_codes::REQUEST_FAILED,
                "Ruvi is already changing packages for a plugin. Try again when it ends.",
            )));
        }
        let (dirs, wanted, paths) = (self.dirs.clone(), self.wanted.clone(), self.paths.clone());
        let (wake, on_changed) = (Arc::clone(&self.wake), Arc::clone(&self.on_changed));
        let running = Arc::clone(&self.running);
        spawn_or_fail(call, move |call| {
            let result = execute(&paths, &dirs, &wanted, &params);
            running.store(false, Ordering::Release);
            match result {
                Ok(report) => {
                    for kind in [Kind::Server, Kind::Grammar, Kind::Plugin] {
                        if report.changed(kind) {
                            on_changed(kind);
                        }
                    }
                    call.respond(to_value(&run_result(&report)));
                }
                Err(error) => call.respond(Err(run_error(&error))),
            }
            wake();
        });
        // `spawn_or_fail` answered the plugin if no thread could start.
        if self.running.load(Ordering::Acquire) && !thread_alive() {
            self.running.store(false, Ordering::Release);
        }
    }

    /// The question to show the user now, once; `None` when nothing is new.
    /// The caller shows it only when no other prompt is on the screen.
    pub fn take_prompt(&mut self) -> Option<String> {
        if self.shown {
            return None;
        }
        let asked = self.asking.front()?;
        self.shown = true;
        Some(prompt_text(&asked.call.plugin, &asked.params))
    }

    /// Feeds a key to the question. `None` when there is no question on the
    /// screen (the key is not for us); `Some(message)` otherwise: the status
    /// message to show once the user answered, or an empty string while the
    /// question stays open.
    pub fn prompt_key(&mut self, key: KeyPress) -> Option<String> {
        if !self.shown {
            return None;
        }
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        let yes = match key.code {
            KeyCode::Char('y' | 'Y') if plain => true,
            KeyCode::Char('n' | 'N') if plain => false,
            KeyCode::Esc => false,
            KeyCode::Char('c') if key.modifiers.ctrl => false,
            _ => return Some(String::new()),
        };
        let Asked { call, params } = self.asking.pop_front()?;
        self.shown = false;
        let plugin = call.plugin.clone();
        if yes {
            self.start(call, params);
            Some(format!("Plugin {plugin}: changing packages..."))
        } else {
            call.respond(Err(ResponseError::new(
                error_codes::PERMISSION_DENIED_CODE,
                "the user declined the package change",
            )));
            Some(format!("Plugin {plugin}: package change declined"))
        }
    }
}

/// Runs `work` on a named thread. If no thread can start, answers the call
/// with an error instead.
fn spawn_or_fail(call: HostCall, work: impl FnOnce(HostCall) + Send + 'static) {
    // The call moves into the thread; keep a way to answer if spawning fails.
    let slot = Arc::new(std::sync::Mutex::new(Some(call)));
    let for_thread = Arc::clone(&slot);
    let spawned = thread::Builder::new()
        .name("ruvi-plugin-packages".to_owned())
        .spawn(move || {
            let call = for_thread
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(call) = call {
                work(call);
            }
        });
    if spawned.is_err()
        && let Some(call) = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    {
        call.respond(Err(ResponseError::new(
            error_codes::REQUEST_FAILED,
            "Ruvi could not start a worker thread",
        )));
    }
}
