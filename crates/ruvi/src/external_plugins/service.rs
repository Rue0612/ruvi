//! `service/start`: a plugin asks Ruvi to run the service its manifest names
//! (decision 0071). The call has no parameters, and what a plugin sends is
//! never read. The work waits on a worker thread; the user's question goes
//! through the queue of the plugins' questions.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    ConfirmChoice, ServiceStartResult, ServiceState, UiConfirmParams, methods,
};
use ruvi_protocols::plugin_host::HostCall;

use super::confirm::{ConfirmQueue, ConfirmReply};
use super::{Externals, to_value};
use crate::service::{Question, Services, Start};
use crate::services_process::SERVICES_FLAG;

const TITLE: &str = "Start its service?";
const DECLINE: &str = "decline";
const START: &str = "start";
/// Name of the worker threads.
const WORKER_THREAD: &str = "ruvi-plugin-service";

/// What a worker found out about a plugin's service.
type News = (String, Result<Start, String>);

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
    /// The repository in the question put to the user, by plugin.
    asked: BTreeMap<String, String>,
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
            asked: BTreeMap::new(),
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
            tracing::warn!(target: "ruvi::plugin", "ruvi {SERVICES_FLAG}: {err}");
        }
    }

    /// Takes `call` when it is `service/start`; gives it back otherwise.
    pub(super) fn serve(&mut self, call: HostCall) -> Option<HostCall> {
        if call.method != methods::SERVICE_START {
            return Some(call);
        }
        self.start(call, None);
        None
    }

    /// Starts the service of the plugin behind `call`, once the yes to
    /// `allowed`, a repository, is saved.
    fn start(&mut self, call: HostCall, allowed: Option<String>) {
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
            let found = place.and_then(|project| {
                allowed.map_or(Ok(()), |url| services.allow(&name, &url))?;
                services.start(&name, &project)
            });
            let _ = sender.send((name, found));
            wake();
        };
        let worker = std::thread::Builder::new().name(WORKER_THREAD.to_owned());
        if let Err(err) = worker.spawn(work) {
            let _ = self.sender.send((plugin, Err(err.to_string())));
        }
    }

    /// Answers the calls whose service runs or failed, and puts a question to
    /// the user for the others. Returns what the user should know.
    pub(super) fn poll(&mut self, questions: &mut ConfirmQueue<HostCall>) -> Vec<String> {
        let mut messages = Vec::new();
        while let Ok((plugin, found)) = self.news.try_recv() {
            let mut calls = self.waiting.remove(&plugin).unwrap_or_default();
            let answer = match found {
                Ok(Start::Ready(result)) => Ok(to_value(&result)),
                Ok(Start::Ask(question)) => {
                    // An older call can be of a plugin that was restarted.
                    if !questions.asks(&plugin, methods::SERVICE_START)
                        && let Some(call) = calls.pop()
                    {
                        let asked = question_params(&question);
                        self.asked.insert(plugin, question.url);
                        questions.enqueue_question(call, Ok(asked));
                    }
                    Err("Ruvi is asking the user whether it may start".to_owned())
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

    /// Acts on the user's answer to the question of [`Self::poll`].
    fn answer(&mut self, reply: ConfirmReply<HostCall>) {
        let url = self.asked.remove(&reply.plugin);
        match url.filter(|_| reply.result.choice.as_deref() == Some(START)) {
            Some(url) => self.start(reply.request_id, Some(url)),
            None => reply.request_id.respond(Ok(to_value(&ServiceStartResult {
                state: ServiceState::Declined,
                update_pending: false,
            }))),
        }
    }
}

impl Externals {
    /// Gives a plugin the user's answer to its question.
    pub(crate) fn answer(&mut self, reply: ConfirmReply<HostCall>) {
        if reply.request_id.method == methods::SERVICE_START {
            self.services.answer(reply);
        } else {
            self.ui.answer(reply);
        }
    }
}

/// What each capability that a service can have lets it do, in the user's
/// words.
const RIGHTS: [(Capability, &str); 5] = [
    (Capability::ProjectRead, "read the project's files"),
    (Capability::ProjectWrite, "change them"),
    (Capability::GitWrite, "change its commits and branches"),
    (Capability::Exec, "run the programs of this computer"),
    (
        Capability::ListenLocal,
        "let its own programs connect to it",
    ),
];

/// The question about a service. The safe answer comes first, and no key says
/// yes: it is a yes for good (decision 0058).
fn question_params(question: &Question) -> UiConfirmParams {
    let choice = |id: &str, label: &str| ConfirmChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        shortcut: None,
    };
    // In the order that reads best.
    let mut rights: Vec<_> = RIGHTS
        .iter()
        .filter(|(capability, _)| question.granted.contains(capability))
        .map(|(_, right)| *right)
        .collect();
    let last = rights.pop();
    let rights = match last {
        Some(last) if rights.is_empty() => format!(" It can {last}."),
        Some(last) => format!(" It can {}, and {last}.", rights.join(", ")),
        None => String::new(),
    };
    let env = if question.env.is_empty() {
        String::new()
    } else {
        format!(" It gets your {}.", question.env.join(", "))
    };
    UiConfirmParams {
        title: TITLE.to_owned(),
        message: format!(
            "{program} comes with this plugin. It runs in a sandbox, for the project {project}\n\
             It keeps files in a folder of its own.{rights}{env}\n\
             It can't open your other files, and it has no internet. \
             It goes on after Ruvi closes, until its work ends.\n\
             Repository: {url}\n\
             Ruvi asks once for this repository. config.toml says what it can do in each project.",
            program = question.program,
            project = question.project.display(),
            url = question.url
        ),
        choices: vec![choice(DECLINE, "Don't start"), choice(START, "Start it")],
        cancel_id: Some(DECLINE.to_owned()),
        default_id: None,
        approve_id: None,
        chat: None,
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "service_tests.rs"]
mod tests;
