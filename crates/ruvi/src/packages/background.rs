//! The package sync that runs in the background after Frame 1.

use std::sync::mpsc;

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Kind, Manager, Outcome};

use super::{catalogs, config_problems, dirs, wanted};
use crate::config::{RuviConfig, XdgPaths};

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
    for problem in config_problems(config) {
        tracing::warn!("{problem}");
    }
    let wanted = wanted(config);
    // Disk and network work (the first-start config.toml too) stays off the main thread.
    let _ = std::thread::Builder::new()
        .name("ruvi-packages".to_owned())
        .spawn(move || {
            crate::config::shipped::write_on_first_start(&paths);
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
