//! `service/start`: a plugin asks Ruvi to run the service its manifest names
//! (decision 0071). The call has no parameters, and what a plugin sends is
//! never read. Nothing asks the user: the plugin's `service` section in
//! `config.toml` is the yes. The work waits on a worker thread.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::methods;
use ruvi_protocols::plugin_host::HostCall;

use super::to_value;
use crate::service::Services;
use crate::services_process::{SERVICES_FLAG, Started};

/// Name of the worker threads.
const WORKER_THREAD: &str = "ruvi-plugin-service";

/// What came of starting a plugin's service.
type News = (String, Result<Started, String>);

/// Serves `service/start` for the plugins.
pub(super) struct ServiceBridge {
    pub(super) services: Services,
    /// The folder open in this window.
    project: Option<ProjectRoot>,
    /// Whether this window runs its plugins in bubblewrap. Without it any of
    /// them reaches the sockets of every service.
    pub(super) is_confined: bool,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The calls that wait for a worker, by plugin. A plugin has one worker.
    waiting: BTreeMap<String, Vec<HostCall>>,
    sender: mpsc::Sender<News>,
    news: mpsc::Receiver<News>,
}

impl fmt::Debug for ServiceBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceBridge")
            .field("services", &self.services)
            .field("waiting", &self.waiting.keys())
            .finish_non_exhaustive()
    }
}

impl ServiceBridge {
    pub(super) fn new(
        services: Services,
        project: Option<ProjectRoot>,
        is_confined: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (sender, news) = mpsc::channel();
        Self {
            services,
            project,
            is_confined,
            wake,
            waiting: BTreeMap::new(),
            sender,
            news,
        }
    }

    /// Where the service of `plugin` takes this window. `None` when none can
    /// run for it.
    pub(super) fn socket(&self, plugin: &str) -> Option<PathBuf> {
        let project = self.project.as_ref().filter(|_| self.is_confined)?;
        self.services.process().client_socket(plugin, project)
    }

    /// The folder a service would run for.
    fn place(&self) -> Result<ProjectRoot, String> {
        if !self.is_confined {
            return Err(
                "a service runs only when this Ruvi started with bubblewrap. \
                 Install it with your system's package manager and open Ruvi again"
                    .to_owned(),
            );
        }
        let none = "a service works on one project, and this Ruvi has none open";
        self.project.clone().ok_or_else(|| none.to_owned())
    }

    /// Keeps the process that manages services while this window is open, if it
    /// runs. A window with a plugin that may use a service does this.
    pub(super) fn join(&self) {
        let process = self.services.process().clone();
        let worker = std::thread::Builder::new().name(WORKER_THREAD.to_owned());
        if let Err(err) = worker.spawn(move || process.join()) {
            log::warn!(target: "ruvi::plugin", "ruvi {SERVICES_FLAG}: {err}");
        }
    }

    /// Takes `call` when it is `service/start`; gives it back otherwise.
    pub(super) fn serve(&mut self, call: HostCall) -> Option<HostCall> {
        if call.method != methods::SERVICE_START {
            return Some(call);
        }
        self.start(call);
        None
    }

    /// Starts the service of the plugin behind `call`.
    fn start(&mut self, call: HostCall) {
        let plugin = call.plugin.clone();
        let calls = self.waiting.entry(plugin.clone()).or_default();
        calls.push(call);
        if calls.len() > 1 {
            return;
        }
        let (services, place) = (self.services.clone(), self.place());
        let (sender, wake) = (self.sender.clone(), Arc::clone(&self.wake));
        let name = plugin.clone();
        let work = move || {
            let started = place.and_then(|project| services.start(&name, &project));
            let _ = sender.send((name, started));
            wake();
        };
        let worker = std::thread::Builder::new().name(WORKER_THREAD.to_owned());
        if let Err(err) = worker.spawn(work) {
            let _ = self.sender.send((plugin, Err(err.to_string())));
        }
    }

    /// Answers the calls whose service runs or failed. Returns what the user
    /// should know.
    pub(super) fn poll(&mut self) -> Vec<String> {
        let mut messages = Vec::new();
        while let Ok((plugin, started)) = self.news.try_recv() {
            let calls = self.waiting.remove(&plugin).unwrap_or_default();
            let answer = match started {
                Ok(Started { result, told }) => {
                    messages.extend(told.map(|why| format!("Plugin {plugin}: its service {why}")));
                    Ok(to_value(&result))
                }
                Err(reason) => {
                    let failed = format!("Plugin {plugin}: its service did not start");
                    // Only the newest message stays on the screen, and the
                    // reason with its paths is longer than a line.
                    messages.push(format!("{failed}: {reason}"));
                    messages.push(format!("{failed} (:messages says why)"));
                    Err(reason)
                }
            };
            for call in calls {
                call.respond(
                    answer
                        .clone()
                        .map_err(|reason| ResponseError::new(error_codes::REQUEST_FAILED, reason)),
                );
            }
        }
        messages
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "service_tests.rs"]
mod tests;
