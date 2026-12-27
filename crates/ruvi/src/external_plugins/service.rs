//! `service/start`: a plugin asks Ruvi to run the service its manifest names
//! (decision 0066). The call has no parameters, and what a plugin sends is
//! never read. The work waits on a worker thread; the user's question goes
//! through the queue of the plugins' questions.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, mpsc};

use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    ConfirmChoice, ServiceStartResult, ServiceState, UiConfirmParams, methods,
};
use ruvi_protocols::plugin_host::HostCall;

use super::confirm::{ConfirmQueue, ConfirmReply};
use super::{Externals, to_value};
use crate::service::{Question, Services, Start};
use crate::services_process::{SERVICES_FLAG, ServicesProcess};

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
    pub(super) process: ServicesProcess,
    /// The variables each plugin's service gets besides the usual ones.
    env: BTreeMap<String, Vec<String>>,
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
        process: ServicesProcess,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (sender, news) = mpsc::channel();
        Self {
            services,
            process,
            env: BTreeMap::new(),
            wake,
            waiting: BTreeMap::new(),
            asked: BTreeMap::new(),
            sender,
            news,
        }
    }

    /// Sets the variables the service of `plugin` gets: those of its own
    /// table, because one service serves every project.
    pub(super) fn set_env(&mut self, plugin: &str, env: Vec<String>) {
        self.env.insert(plugin.to_owned(), env);
    }

    /// Keeps the process that manages services while this window is open, if it
    /// runs. A window with a plugin that may use a service does this.
    pub(super) fn join(&self) {
        let process = self.process.clone();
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
        let (services, process) = (self.services.clone(), self.process.clone());
        let env = self.env.get(&plugin).cloned().unwrap_or_default();
        let (sender, wake) = (self.sender.clone(), Arc::clone(&self.wake));
        let name = plugin.clone();
        let work = move || {
            let saved = allowed.map_or(Ok(()), |url| services.allow(&name, &url));
            let runs = process.start();
            let found = saved
                .and(runs.map_err(|err| format!("ruvi {SERVICES_FLAG}: {err}")))
                .and_then(|()| services.start(&name, &env));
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

/// The question about a service. The safe answer comes first, and no key says
/// yes: it is a yes for good (decision 0058).
fn question_params(question: &Question) -> UiConfirmParams {
    let choice = |id: &str, label: &str| ConfirmChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        shortcut: None,
    };
    UiConfirmParams {
        title: TITLE.to_owned(),
        message: format!(
            "{program} runs outside the plugin sandbox: it can read and change your files, run programs and use the internet, like you.\n\
             It goes on after Ruvi closes, until its work ends.\n\
             Repository: {url}\n\
             Ruvi asks this once for this repository, and not again for its updates.",
            program = question.program,
            url = question.url
        ),
        choices: vec![choice(DECLINE, "Don't start"), choice(START, "Start it")],
        cancel_id: Some(DECLINE.to_owned()),
        default_id: None,
        approve_id: None,
        chat: None,
    }
}

#[cfg(all(test, unix))]
#[path = "service_tests.rs"]
mod tests;
