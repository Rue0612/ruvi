//! The package sync that runs in the background after Frame 1.

use std::sync::mpsc;

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Kind, Manager, Outcome, ProgramRefresh, Report, Wanted};
use ruvi_core::sandbox::Unsandboxed;
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

use super::{catalogs, config_problems, dirs, wanted};
use crate::config::{RuviConfig, XdgPaths};

/// Group name used by package jobs in the shared progress overlay.
pub const PROGRESS_GROUP: &str = "packages";
/// Progress token used by startup background sync.
const SYNC_TOKEN: &str = "sync";

/// The events [`spawn_sync`] sends to the event loop.
pub struct SyncEvents<E, P, M, G> {
    /// Grammars changed on disk.
    pub grammars: E,
    /// Language servers changed on disk.
    pub servers: E,
    /// These plugins were installed or updated (decision 0019).
    pub plugins: P,
    /// A message for the command line: a server Ruvi cannot install (with
    /// how the user can) or a plugin that failed to install.
    pub message: M,
    /// Progress updates for the shared bottom-right overlay.
    pub progress: G,
}

/// What [`spawn_sync`] does while packages are already being changed, by
/// another Ruvi or by this one's own startup sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenBusy {
    /// Give up quietly: the next start tries again.
    Skip,
    /// Wait for the other change: the user is waiting for this one.
    Wait,
}

/// Syncs packages in the background after startup, so a new machine with
/// the user's `config.toml` and `packages.lock` gets the same packages, and
/// the first start gets the plugins of the shipped `config.toml`. Sends one
/// of `events` for each kind that changed and a message for what failed
/// ([`events_for`]).
pub fn spawn_sync<E, P, M, G>(
    paths: XdgPaths,
    config: &RuviConfig,
    when_busy: WhenBusy,
    tx: mpsc::SyncSender<E>,
    events: SyncEvents<E, P, M, G>,
) where
    E: Clone + Send + 'static,
    P: Fn(Vec<String>) -> E + Send + 'static,
    M: Fn(String) -> E + Send + 'static,
    G: Fn(ProgressEvent) -> E + Send + 'static,
{
    for problem in config_problems(config) {
        tracing::warn!("{problem}");
    }
    let mut wanted = wanted(config);
    filter_unsandboxed(&mut wanted, Unsandboxed::current());
    // Disk and network work (the first-start config.toml too) stays off the main thread.
    let _ = std::thread::Builder::new()
        .name("ruvi-packages".to_owned())
        .spawn(move || {
            crate::config::shipped::write_on_first_start(&paths);
            let dirs = dirs(&paths);
            let (grammars, servers) = catalogs(&paths, &mut std::io::sink());
            let mut started = false;
            let wait = when_busy == WhenBusy::Wait;
            let report = match Manager::open(&dirs, &grammars, &servers, wait) {
                Ok(manager) => {
                    manager.sync_with_progress(&wanted, ProgramRefresh::IfMissing, |kind, name| {
                        let message = Some(format!("installing {kind} {name}"));
                        let kind = if started {
                            ProgressKind::Report {
                                message,
                                percentage: None,
                            }
                        } else {
                            started = true;
                            ProgressKind::Begin {
                                title: SYNC_TOKEN.to_owned(),
                                message,
                                percentage: None,
                            }
                        };
                        let _ = tx.send((events.progress)(ProgressEvent {
                            server: PROGRESS_GROUP.to_owned(),
                            token: SYNC_TOKEN.to_owned(),
                            kind,
                        }));
                    })
                }
                Err(PackageError::Busy) => return,
                Err(e) => Err(e),
            };
            if started {
                let end_message = match &report {
                    Ok(r) if r.failed() => Some("Completed with errors".to_owned()),
                    Ok(_) => None,
                    Err(_) => Some("Failed".to_owned()),
                };
                let _ = tx.send((events.progress)(ProgressEvent {
                    server: PROGRESS_GROUP.to_owned(),
                    token: SYNC_TOKEN.to_owned(),
                    kind: ProgressKind::End {
                        message: end_message,
                    },
                }));
            }
            match report {
                Ok(report) => {
                    for change in &report.changes {
                        if matches!(change.outcome, Outcome::Failed(_) | Outcome::Missing(_)) {
                            tracing::warn!("{change}");
                        } else {
                            tracing::info!("{change}");
                        }
                    }
                    for event in events_for(&report, &events) {
                        let _ = tx.send(event);
                    }
                }
                Err(e) => tracing::warn!("package sync failed: {e}"),
            }
        });
}

/// Drops plugins that cannot start on `unsandboxed` so background sync never
/// downloads a plugin Ruvi will immediately refuse to launch (decision 0006).
pub(super) fn filter_unsandboxed(wanted: &mut Wanted, unsandboxed: Option<Unsandboxed>) {
    let Some(os) = unsandboxed else {
        return;
    };
    wanted.plugins.retain(|spec| {
        if os.check(spec.allow_unsandboxed, &spec.name).is_ok() {
            true
        } else {
            tracing::debug!(
                plugin = %spec.name,
                "skipping background install: allow_unsandboxed is not set on this system"
            );
            false
        }
    });
}

/// The events a sync `report` calls for, in the order to send them: the
/// changed kinds, then one message. A plugin that failed to install (no
/// network on the first start, for example) gets the message, so the user
/// knows why its home screen or commands are missing; otherwise a server
/// Ruvi cannot install does.
pub fn events_for<E, P, M, G>(report: &Report, events: &SyncEvents<E, P, M, G>) -> Vec<E>
where
    E: Clone,
    P: Fn(Vec<String>) -> E,
    M: Fn(String) -> E,
{
    let mut out = Vec::new();
    if report.changed(Kind::Grammar) {
        out.push(events.grammars.clone());
    }
    if report.changed(Kind::Server) {
        out.push(events.servers.clone());
    }
    let plugins: Vec<String> = report
        .changes
        .iter()
        .filter(|c| {
            c.kind == Kind::Plugin
                && matches!(c.outcome, Outcome::Installed(_) | Outcome::Updated { .. })
        })
        .map(|c| c.name.clone())
        .collect();
    if !plugins.is_empty() {
        out.push((events.plugins)(plugins));
    }
    let failed_plugin = report.changes.iter().find_map(|c| match &c.outcome {
        Outcome::Failed(err) if c.kind == Kind::Plugin => Some(format!(
            "Could not install plugin {}: {err}. Ruvi tries again at the next start",
            c.name
        )),
        _ => None,
    });
    if let Some(message) = failed_plugin.or_else(|| report.missing().next().map(str::to_owned)) {
        out.push((events.message)(message));
    }
    out
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;
