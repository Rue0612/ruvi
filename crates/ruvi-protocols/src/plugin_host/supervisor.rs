//! The supervisor thread and the [`PluginHost`] handle the editor thread uses.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc as async_mpsc, oneshot};

use super::actor::{Msg, actor_main};
use super::launch::Launch;
use super::options::HostOptions;
use crate::jsonrpc::ResponseError;
use crate::plugin::{
    Capability, CommandArg, CommandCompleteParams, CommandRunParams, PullRequestListParams,
    PullRequestListResult, PullRequestState, PullRequestStateParams,
};

/// A plugin the host knows about.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginDef {
    /// How to start it (and what it is granted).
    pub launch: Launch,
    /// Events that start the plugin when it is not running (`[activation]
    /// events` in its manifest). With `editor-read` they are also delivered,
    /// without `subscribe`; without it they only start the plugin.
    pub activation_events: BTreeSet<String>,
    /// Capabilities the manifest asked for that `config.toml` does not
    /// allow. The user is told once, when the plugin first starts.
    pub missing: Vec<Capability>,
}

/// Where a plugin is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginState {
    /// Registered, not running.
    Idle,
    /// Process spawned, `initialize` not answered yet.
    Starting,
    /// Running.
    Running,
    /// Crashed; may start again at this time.
    Backoff {
        /// Earliest next start.
        retry_at: Instant,
    },
    /// Crashed too often; needs [`PluginHost::reset`].
    Quarantined,
}

/// What [`PluginHost::status`] reports about a plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginStatus {
    /// Where the plugin is.
    pub state: PluginState,
    /// Crashes since Ruvi started (or since the last reset).
    pub crashes: u32,
    /// Why the plugin last crashed or failed to start.
    pub last_error: Option<String>,
    /// Editor events it receives besides its activation events.
    pub subscribed: BTreeSet<String>,
}

impl PluginStatus {
    const fn idle() -> Self {
        Self {
            state: PluginState::Idle,
            crashes: 0,
            last_error: None,
            subscribed: BTreeSet::new(),
        }
    }
}

/// A call from a plugin that the editor thread must answer.
///
/// The host already checked that the method exists and that the plugin has
/// the capability it needs. Answer with [`HostCall::respond`]; a call dropped
/// without an answer fails with an internal error.
#[derive(Debug)]
pub struct HostCall {
    /// Plugin that made the call.
    pub plugin: String,
    /// Everything the plugin is granted, for checks that depend on the params.
    pub granted: Arc<BTreeSet<Capability>>,
    /// Method (`ui/open`, `editor/text`, ...).
    pub method: String,
    /// Parameters (`null` when the plugin sent none).
    pub params: Value,
    reply: oneshot::Sender<Result<Value, ResponseError>>,
}

impl HostCall {
    pub(super) fn new(
        plugin: String,
        granted: Arc<BTreeSet<Capability>>,
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<Value, ResponseError>>,
    ) -> Self {
        Self {
            plugin,
            granted,
            method,
            params,
            reply,
        }
    }

    /// Answers the plugin.
    pub fn respond(self, result: Result<Value, ResponseError>) {
        let _ = self.reply.send(result);
    }
}

/// Something the editor thread should look at (see [`PluginHost::poll`]).
#[derive(Debug)]
pub enum HostEvent {
    /// A plugin called Ruvi.
    Call(HostCall),
    /// Tell the user (command line message).
    Notice {
        /// Plugin the message is about.
        plugin: String,
        /// Text, ready to show.
        message: String,
    },
    /// A `command/run` finished.
    CommandFinished {
        /// Plugin that ran the command.
        plugin: String,
        /// Command name.
        command: String,
        /// `Err` carries the message to show the user.
        result: Result<(), String>,
    },
    /// The answer to [`PluginHost::complete`]: empty when the plugin is not
    /// running, failed or did not answer in time.
    Completed {
        /// Plugin that was asked.
        plugin: String,
        /// What it was asked.
        params: CommandCompleteParams,
        /// The values it gave.
        items: Vec<CommandArg>,
    },
    /// The answer to [`PluginHost::list_pulls`].
    PullsListed {
        /// Plugin that was asked.
        plugin: String,
        /// What it was asked.
        params: PullRequestListParams,
        /// The list, or why there is none, for the user.
        result: Result<PullRequestListResult, String>,
    },
    /// The answer to [`PluginHost::open_pull`].
    PullOpened {
        /// Plugin that was asked.
        plugin: String,
        /// The finished review it is of.
        review: u64,
        /// The number of the pull request, or why there is none, for the user.
        result: Result<u32, String>,
    },
    /// The answer to [`PluginHost::ask_pull_state`].
    PullState {
        /// The open review that continues the pull request.
        review: u64,
        /// What it was asked.
        params: PullRequestStateParams,
        /// `None` when the plugin can't tell.
        state: Option<PullRequestState>,
    },
    /// The answer to [`PluginHost::comment_on_pull`].
    PullCommented(super::pulls::Commented),
}

type StatusMap = Arc<Mutex<BTreeMap<String, PluginStatus>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How tasks reach the editor thread and the shared status.
#[derive(Clone)]
pub(super) struct Out {
    events: Sender<HostEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    status: StatusMap,
}

impl Out {
    pub(super) fn send(&self, event: HostEvent) {
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }

    pub(super) fn notice(&self, plugin: &str, message: String) {
        self.send(HostEvent::Notice {
            plugin: plugin.to_owned(),
            message,
        });
    }

    pub(super) fn update(&self, plugin: &str, f: impl FnOnce(&mut PluginStatus)) {
        f(lock(&self.status)
            .entry(plugin.to_owned())
            .or_insert_with(PluginStatus::idle));
    }
}

// ---------------------------------------------------------------------------
// The supervisor: routes commands to the plugin tasks

pub(super) enum Cmd {
    Register(Box<PluginDef>),
    To { plugin: String, msg: Msg },
    Event { event: String, params: Value },
    Shutdown(Sender<()>),
}

async fn supervise(mut rx: async_mpsc::UnboundedReceiver<Cmd>, options: HostOptions, out: Out) {
    let mut actors: HashMap<String, async_mpsc::UnboundedSender<Msg>> = HashMap::new();
    while let Some(cmd) = rx.recv().await {
        match cmd {
            Cmd::Register(def) => {
                let def = *def;
                let name = def.launch.name.clone();
                let (tx, actor_rx) = async_mpsc::unbounded_channel();
                tokio::spawn(actor_main(def, options, actor_rx, tx.clone(), out.clone()));
                actors.insert(name, tx);
            }
            Cmd::To { plugin, msg } => match actors.get(&plugin) {
                Some(tx) => {
                    let _ = tx.send(msg);
                }
                None => {
                    if let Msg::Run(params) = msg {
                        out.send(HostEvent::CommandFinished {
                            command: params.name,
                            result: Err(format!("Unknown plugin {plugin}")),
                            plugin,
                        });
                    }
                }
            },
            Cmd::Event { event, params } => {
                for tx in actors.values() {
                    let _ = tx.send(Msg::Event {
                        event: event.clone(),
                        params: params.clone(),
                    });
                }
            }
            Cmd::Shutdown(done) => {
                let deadline = tokio::time::Instant::now()
                    + options.shutdown_timeout * 2
                    + Duration::from_secs(1);
                let acks: Vec<_> = actors
                    .values()
                    .filter_map(|tx| {
                        let (ack, wait) = oneshot::channel();
                        tx.send(Msg::Shutdown(ack)).ok().map(|()| wait)
                    })
                    .collect();
                for wait in acks {
                    let _ = tokio::time::timeout_at(deadline, wait).await;
                }
                let _ = done.send(());
                return;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The handle for the editor thread

struct Running {
    cmds: async_mpsc::UnboundedSender<Cmd>,
    thread: JoinHandle<()>,
}

/// Starts, feeds and stops external plugins. Used from the editor thread.
///
/// Nothing runs (not even the supervisor thread) until a plugin is used.
pub struct PluginHost {
    options: HostOptions,
    pub(super) out: Out,
    events: Receiver<HostEvent>,
    defs: Vec<PluginDef>,
    activation: BTreeSet<String>,
    running: Option<Running>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("plugins", &self.defs.len())
            .field("running", &self.running.is_some())
            .finish_non_exhaustive()
    }
}

impl PluginHost {
    /// A host with no plugins. `wake` is called (from the supervisor thread)
    /// whenever [`PluginHost::poll`] has something new, so the editor loop
    /// can wake up and redraw.
    #[must_use]
    pub fn new(options: HostOptions, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (events_tx, events) = mpsc::channel();
        Self {
            options,
            out: Out {
                events: events_tx,
                wake,
                status: Arc::default(),
            },
            events,
            defs: Vec::new(),
            activation: BTreeSet::new(),
            running: None,
        }
    }

    /// Records a plugin. Does not start it.
    pub fn register(&mut self, def: PluginDef) {
        self.activation
            .extend(def.activation_events.iter().cloned());
        self.out.update(&def.launch.name, |_| {});
        if let Some(running) = &self.running {
            let _ = running.cmds.send(Cmd::Register(Box::new(def.clone())));
        }
        self.defs.push(def);
    }

    /// Whether any plugin is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// Whether the supervisor thread was started.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Starts the supervisor thread on first use.
    fn cmds(&mut self) -> Option<&async_mpsc::UnboundedSender<Cmd>> {
        if self.running.is_none() {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    self.out
                        .notice("", format!("Cannot start the plugin runtime: {err}"));
                    return None;
                }
            };
            let (tx, rx) = async_mpsc::unbounded_channel();
            for def in &self.defs {
                let _ = tx.send(Cmd::Register(Box::new(def.clone())));
            }
            let (options, out) = (self.options, self.out.clone());
            let thread = std::thread::Builder::new()
                .name("ruvi-plugin-host".to_owned())
                .spawn(move || runtime.block_on(supervise(rx, options, out)));
            match thread {
                Ok(thread) => {
                    self.running = Some(Running { cmds: tx, thread });
                }
                Err(err) => {
                    self.out
                        .notice("", format!("Cannot start the plugin thread: {err}"));
                    return None;
                }
            }
        }
        self.running.as_ref().map(|r| &r.cmds)
    }

    pub(super) fn send(&mut self, cmd: Cmd) {
        if let Some(cmds) = self.cmds() {
            let _ = cmds.send(cmd);
        }
    }

    pub(super) fn tell(&mut self, plugin: &str, msg: Msg) {
        self.send(Cmd::To {
            plugin: plugin.to_owned(),
            msg,
        });
    }

    /// Whether `plugin` is registered with `capability`.
    pub(super) fn is_granted(&self, plugin: &str, capability: Capability) -> bool {
        let mut defs = self.defs.iter().map(|def| &def.launch);
        defs.any(|launch| launch.name == plugin && launch.granted.contains(&capability))
    }

    /// Runs one of the plugin's commands, starting the plugin if needed. The
    /// outcome arrives as [`HostEvent::CommandFinished`].
    pub fn run_command(&mut self, plugin: &str, params: CommandRunParams) {
        self.tell(plugin, Msg::Run(params));
    }

    /// Asks `plugin` for the values of the argument being typed
    /// (`command/complete`). Never starts the plugin. The answer arrives as
    /// [`HostEvent::Completed`].
    pub fn complete(&mut self, plugin: &str, params: CommandCompleteParams) {
        self.tell(plugin, Msg::Complete(params));
    }

    /// Starts the plugin now (`startup = true`, or a filetype it handles).
    pub fn activate(&mut self, plugin: &str) {
        self.tell(plugin, Msg::Activate);
    }

    /// Sends a notification (`ui/key`, `ui/closed`) to `plugin` if it is
    /// running. A plugin that is not running misses it: it is never started
    /// for a notification.
    pub fn notify(&mut self, plugin: &str, method: &'static str, params: Value) {
        self.tell(plugin, Msg::Notify { method, params });
    }

    /// Replaces the events a running plugin receives besides its activation events
    /// (`editor/subscribe`).
    pub fn set_subscription(&mut self, plugin: &str, events: BTreeSet<String>) {
        self.tell(plugin, Msg::Subscribe(events));
    }

    /// Stops the plugin if it runs and forgets its crashes, so that a
    /// quarantined (or backing-off) one can start again.
    pub fn reset(&mut self, plugin: &str) {
        self.tell(plugin, Msg::Reset);
    }

    /// Whether some plugin would act on `event`: it activates on it, or a
    /// running plugin subscribed to it. Cheap; call before building `params`.
    #[must_use]
    pub fn wants_event(&self, event: &str) -> bool {
        self.activation.contains(event)
            || lock(&self.out.status)
                .values()
                .any(|s| s.subscribed.contains(event))
    }

    /// Sends an `editor/event` (`params` is its body) to every plugin that
    /// activates on or subscribed to `event`. A plugin without `editor-read`
    /// only starts. Does nothing when [`PluginHost::wants_event`] is false.
    pub fn emit(&mut self, event: &str, params: Value) {
        if self.wants_event(event) {
            self.send(Cmd::Event {
                event: event.to_owned(),
                params,
            });
        }
    }

    /// Everything that happened since the last call, oldest first.
    pub fn poll(&mut self) -> Vec<HostEvent> {
        self.events.try_iter().collect()
    }

    /// The state of every registered plugin.
    #[must_use]
    pub fn status(&self) -> BTreeMap<String, PluginStatus> {
        lock(&self.out.status).clone()
    }

    /// Stops every plugin politely (`shutdown`, `exit`), killing the ones
    /// that do not exit in time, and ends the supervisor thread. Waits at
    /// most about twice `shutdown_timeout`. Safe to call twice.
    pub fn shutdown(&mut self) {
        let Some(Running { cmds, thread }) = self.running.take() else {
            return;
        };
        let (done, wait) = mpsc::channel::<()>();
        if cmds.send(Cmd::Shutdown(done)).is_ok() {
            let limit = self.options.shutdown_timeout * 2 + Duration::from_secs(2);
            if wait.recv_timeout(limit).is_ok() {
                let _ = thread.join();
            } else {
                log::warn!(target: "ruvi::plugin", "plugins did not stop in time");
            }
        }
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}
