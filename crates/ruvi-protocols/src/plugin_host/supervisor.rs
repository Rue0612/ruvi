//! The supervisor thread, one task per plugin, and the [`PluginHost`] handle
//! the editor thread uses.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc as async_mpsc, oneshot};

use super::health::{Gate, Health, Verdict};
use super::options::HostOptions;
use super::session::{Launch, Session};
use crate::jsonrpc::{RequestId, ResponseError, error_codes};
use crate::lsp::connection::{Connection, Incoming};
use crate::lsp::mailbox::IncomingReceiver;
use crate::plugin::{
    Access, Capability, CommandRunParams, PERMISSION_DENIED, methods, plugin_method_access,
};

/// A plugin the host knows about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginDef {
    /// How to start it (and what it is granted).
    pub launch: Launch,
    /// Events that start the plugin when it is not running (`[activation]
    /// events` in its manifest). They are delivered without `subscribe`.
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
}

type StatusMap = Arc<Mutex<BTreeMap<String, PluginStatus>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How tasks reach the editor thread and the shared status.
#[derive(Clone)]
struct Out {
    events: Sender<HostEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    status: StatusMap,
}

impl Out {
    fn send(&self, event: HostEvent) {
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }

    fn notice(&self, plugin: &str, message: String) {
        self.send(HostEvent::Notice {
            plugin: plugin.to_owned(),
            message,
        });
    }

    fn update(&self, plugin: &str, f: impl FnOnce(&mut PluginStatus)) {
        f(lock(&self.status)
            .entry(plugin.to_owned())
            .or_insert_with(PluginStatus::idle));
    }
}

// ---------------------------------------------------------------------------
// One task per plugin

enum Msg {
    Run(CommandRunParams),
    Event {
        event: String,
        params: Value,
    },
    Activate,
    /// A notification for a plugin that is already running (`ui/key`); it is
    /// dropped when the plugin is not running, never starts it.
    Notify {
        method: &'static str,
        params: Value,
    },
    Subscribe(BTreeSet<String>),
    Reset,
    Ended {
        generation: u64,
    },
    Shutdown(oneshot::Sender<()>),
}

/// Why a plugin could not be used right now.
enum Refusal {
    Wait(Duration),
    Quarantined,
    /// Starting failed; the user was already told.
    Failed(String),
}

impl Refusal {
    fn message(&self, name: &str) -> String {
        match self {
            Self::Wait(wait) => format!(
                "Plugin {name} crashed a moment ago; try again in {}s",
                wait.as_secs() + 1
            ),
            Self::Quarantined => {
                format!("Plugin {name} crashed too often and is turned off until Ruvi restarts")
            }
            Self::Failed(message) => message.clone(),
        }
    }
}

struct Live {
    session: Session,
    generation: u64,
}

struct Actor {
    def: PluginDef,
    granted: Arc<BTreeSet<Capability>>,
    options: HostOptions,
    health: Health,
    live: Option<Live>,
    generation: u64,
    told_missing: bool,
    told_sandbox: bool,
    inbox: async_mpsc::UnboundedSender<Msg>,
    out: Out,
}

impl Actor {
    fn name(&self) -> &str {
        &self.def.launch.name
    }

    /// The connection of the running plugin, noticing one that already died.
    fn running(&mut self) -> Option<Arc<Connection>> {
        let closed = self.live.as_ref()?.session.conn.is_closed();
        if closed {
            self.on_ended();
            return None;
        }
        self.live.as_ref().map(|l| Arc::clone(&l.session.conn))
    }

    /// Starts the plugin unless it runs, backing off or quarantined.
    async fn ensure_started(&mut self) -> Result<Arc<Connection>, Refusal> {
        if let Some(conn) = self.running() {
            return Ok(conn);
        }
        match self.health.gate(Instant::now()) {
            Gate::Quarantined => return Err(Refusal::Quarantined),
            Gate::Wait(wait) => return Err(Refusal::Wait(wait)),
            Gate::Open => {}
        }
        let name = self.name().to_owned();
        self.out.update(&name, |s| s.state = PluginState::Starting);
        match Session::start(&self.def.launch, &self.options).await {
            Ok((session, incoming)) => {
                self.generation += 1;
                let conn = Arc::clone(&session.conn);
                let subscribed = session.subscribed.clone();
                let sandbox_warning = session.sandbox_warning.clone();
                tokio::spawn(pump(
                    incoming,
                    Arc::clone(&conn),
                    Pump {
                        name: name.clone(),
                        granted: Arc::clone(&self.granted),
                        request_timeout: self.options.request_timeout,
                        long_request_timeout: self.options.long_request_timeout,
                        generation: self.generation,
                        inbox: self.inbox.clone(),
                        out: self.out.clone(),
                    },
                ));
                self.live = Some(Live {
                    session,
                    generation: self.generation,
                });
                self.out.update(&name, |s| {
                    s.state = PluginState::Running;
                    s.subscribed = subscribed;
                });
                self.tell_missing();
                self.tell_sandbox(sandbox_warning);
                Ok(conn)
            }
            Err(err) => {
                let message = self.crashed(&format!("could not start: {err}"));
                Err(Refusal::Failed(message))
            }
        }
    }

    fn tell_missing(&mut self) {
        if self.told_missing || self.def.missing.is_empty() {
            return;
        }
        self.told_missing = true;
        let list = self
            .def
            .missing
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        self.out.notice(
            self.name(),
            format!(
                "Plugin {} wants permissions it was not given (add {list} to allow = [...] in its [[plugin]] entry)",
                self.name()
            ),
        );
    }

    /// Tells the user once (not on every restart) that the kernel could not
    /// enforce the whole sandbox.
    fn tell_sandbox(&mut self, warning: Option<String>) {
        let Some(warning) = warning else { return };
        tracing::warn!(target: "ruvi::plugin", plugin = %self.name(), "{warning}");
        if self.told_sandbox {
            return;
        }
        self.told_sandbox = true;
        self.out
            .notice(self.name(), format!("Plugin {} {warning}", self.name()));
    }

    /// Records a crash, updates the status and tells the user. Returns the
    /// message.
    fn crashed(&mut self, why: &str) -> String {
        let name = self.name().to_owned();
        let now = Instant::now();
        let (state, message) = match self.health.record_crash(now) {
            Verdict::RestartAfter(wait) => (
                PluginState::Backoff {
                    retry_at: now + wait,
                },
                format!("Plugin {name} {why}; it restarts the next time it is used"),
            ),
            Verdict::Quarantine { crashes } => (
                PluginState::Quarantined,
                format!(
                    "Plugin {name} {why}; it crashed {crashes} times in a row and is turned off until Ruvi restarts"
                ),
            ),
        };
        tracing::warn!(target: "ruvi::plugin", "{message}");
        let reason = why.to_owned();
        self.out.update(&name, |s| {
            s.state = state;
            s.crashes += 1;
            s.last_error = Some(reason);
            s.subscribed.clear();
        });
        self.out.notice(&name, message.clone());
        message
    }

    /// The running plugin's output ended without our asking: a crash.
    fn on_ended(&mut self) {
        if let Some(live) = self.live.take() {
            tokio::spawn(live.session.kill());
            self.crashed("stopped unexpectedly");
        }
    }

    async fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Run(params) => self.run_command(params).await,
            Msg::Event { event, params } => self.deliver_event(&event, params).await,
            Msg::Activate => {
                // Failures are already reported; there is no caller to tell.
                let _ = self.ensure_started().await;
            }
            Msg::Notify { method, params } => {
                if let Some(conn) = self.running() {
                    let _ = conn.notify(method, Some(params));
                }
            }
            Msg::Subscribe(events) => {
                let name = self.name().to_owned();
                self.out.update(&name, |s| s.subscribed = events);
            }
            Msg::Reset => {
                self.health.reset();
                let name = self.name().to_owned();
                if self.live.is_none() {
                    self.out.update(&name, |s| {
                        s.state = PluginState::Idle;
                        s.crashes = 0;
                        s.last_error = None;
                    });
                }
            }
            Msg::Ended { generation } => {
                if self
                    .live
                    .as_ref()
                    .is_some_and(|l| l.generation == generation)
                {
                    self.on_ended();
                }
            }
            Msg::Shutdown(ack) => {
                if let Some(live) = self.live.take() {
                    live.session.shutdown(self.options.shutdown_timeout).await;
                }
                let _ = ack.send(());
                return false;
            }
        }
        true
    }

    async fn run_command(&mut self, params: CommandRunParams) {
        let name = self.name().to_owned();
        let command = params.name.clone();
        let conn = match self.ensure_started().await {
            Ok(conn) => conn,
            Err(refusal) => {
                self.out.send(HostEvent::CommandFinished {
                    plugin: name.clone(),
                    command,
                    result: Err(refusal.message(&name)),
                });
                return;
            }
        };
        let out = self.out.clone();
        let timeout = self.options.request_timeout;
        tokio::spawn(async move {
            let value = serde_json::to_value(&params).unwrap_or(Value::Null);
            let result =
                tokio::time::timeout(timeout, conn.request(methods::COMMAND_RUN, Some(value)))
                    .await;
            let result = match result {
                Err(_) => Err(format!(
                    "Plugin {name}: :{command} did not finish in {}s",
                    timeout.as_secs()
                )),
                Ok(Err(err)) => Err(format!("Plugin {name}: :{command}: {err}")),
                Ok(Ok(_)) => Ok(()),
            };
            out.send(HostEvent::CommandFinished {
                plugin: name,
                command,
                result,
            });
        });
    }

    async fn deliver_event(&mut self, event: &str, params: Value) {
        let activates = self.def.activation_events.contains(event);
        let conn = if activates {
            self.ensure_started().await.ok()
        } else {
            let subscribed = self
                .live
                .as_ref()
                .is_some_and(|l| l.session.subscribed.contains(event));
            if subscribed { self.running() } else { None }
        };
        if let Some(conn) = conn {
            let _ = conn.notify(methods::EDITOR_EVENT, Some(params));
        }
    }
}

async fn actor_main(
    def: PluginDef,
    options: HostOptions,
    mut rx: async_mpsc::UnboundedReceiver<Msg>,
    inbox: async_mpsc::UnboundedSender<Msg>,
    out: Out,
) {
    let mut actor = Actor {
        granted: Arc::new(def.launch.granted.iter().copied().collect()),
        health: Health::new(options.restart),
        def,
        options,
        live: None,
        generation: 0,
        told_missing: false,
        told_sandbox: false,
        inbox,
        out,
    };
    while let Some(msg) = rx.recv().await {
        if !actor.handle(msg).await {
            return;
        }
    }
    // The supervisor went away without `Shutdown`: dropping `actor` kills
    // the process (`kill_on_drop`).
}

// ---------------------------------------------------------------------------
// What a running plugin sends

struct Pump {
    name: String,
    granted: Arc<BTreeSet<Capability>>,
    request_timeout: Duration,
    long_request_timeout: Duration,
    generation: u64,
    inbox: async_mpsc::UnboundedSender<Msg>,
    out: Out,
}

/// Calls that answer when a job ends or the user decided, not at once.
fn method_is_long(method: &str) -> bool {
    method == methods::PACKAGES_RUN
}

async fn pump(mut incoming: IncomingReceiver, conn: Arc<Connection>, ctx: Pump) {
    while let Some(message) = incoming.recv().await {
        match message {
            Incoming::Request(req) => {
                let params = req.params.unwrap_or(Value::Null);
                route_call(&conn, &ctx, req.id, req.method, params);
            }
            Incoming::Notification(note) => {
                if note.method == methods::LOG {
                    log_line(&ctx.name, note.params.as_ref());
                } else {
                    tracing::debug!(
                        target: "ruvi::plugin",
                        "{}: ignoring notification `{}`",
                        ctx.name,
                        note.method
                    );
                }
            }
        }
    }
    let _ = ctx.inbox.send(Msg::Ended {
        generation: ctx.generation,
    });
}

fn log_line(plugin: &str, params: Option<&Value>) {
    let field = |name: &str| params.and_then(|p| p.get(name)).and_then(Value::as_str);
    let message = field("message").unwrap_or_default();
    // Plugin text, so show control characters escaped.
    let message = message.escape_debug();
    match field("level") {
        Some("error") => tracing::error!(target: "ruvi::plugin", "{plugin}: {message}"),
        Some("warn") => tracing::warn!(target: "ruvi::plugin", "{plugin}: {message}"),
        Some("debug" | "trace") => tracing::debug!(target: "ruvi::plugin", "{plugin}: {message}"),
        _ => tracing::info!(target: "ruvi::plugin", "{plugin}: {message}"),
    }
}

/// Checks a plugin → Ruvi request and hands it to the editor thread.
fn route_call(conn: &Arc<Connection>, ctx: &Pump, id: RequestId, method: String, params: Value) {
    let refuse = |code: i64, message: String| {
        let _ = conn.respond(id.clone(), Err(ResponseError::new(code, message)));
    };
    match plugin_method_access(&method) {
        None => refuse(
            error_codes::METHOD_NOT_FOUND,
            format!("unknown method `{method}`"),
        ),
        Some(Access::Needs(capability)) if !ctx.granted.contains(&capability) => refuse(
            PERMISSION_DENIED,
            format!("`{method}` needs the `{capability}` permission"),
        ),
        Some(_) if method == methods::LOG => {
            // `log` is a notification; as a request it is just acknowledged.
            let _ = conn.respond(id, Ok(Value::Null));
        }
        Some(_) => {
            let (reply, answer) = oneshot::channel();
            let timeout = if method_is_long(&method) {
                ctx.long_request_timeout
            } else {
                ctx.request_timeout
            };
            ctx.out.send(HostEvent::Call(HostCall {
                plugin: ctx.name.clone(),
                granted: Arc::clone(&ctx.granted),
                method,
                params,
                reply,
            }));
            let conn = Arc::clone(conn);
            tokio::spawn(async move {
                let result = match tokio::time::timeout(timeout, answer).await {
                    Ok(Ok(result)) => result,
                    Ok(Err(_)) => Err(ResponseError::new(
                        error_codes::INTERNAL_ERROR,
                        "Ruvi dropped the call",
                    )),
                    Err(_) => Err(ResponseError::new(
                        error_codes::INTERNAL_ERROR,
                        "Ruvi did not answer in time",
                    )),
                };
                let _ = conn.respond(id, result);
            });
        }
    }
}

// ---------------------------------------------------------------------------
// The supervisor: routes commands to the plugin tasks

enum Cmd {
    Register(PluginDef),
    To { plugin: String, msg: Msg },
    Event { event: String, params: Value },
    Shutdown(Sender<()>),
}

async fn supervise(mut rx: async_mpsc::UnboundedReceiver<Cmd>, options: HostOptions, out: Out) {
    let mut actors: HashMap<String, async_mpsc::UnboundedSender<Msg>> = HashMap::new();
    while let Some(cmd) = rx.recv().await {
        match cmd {
            Cmd::Register(def) => {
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
    out: Out,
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
            let _ = running.cmds.send(Cmd::Register(def.clone()));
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
                let _ = tx.send(Cmd::Register(def.clone()));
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

    fn send(&mut self, cmd: Cmd) {
        if let Some(cmds) = self.cmds() {
            let _ = cmds.send(cmd);
        }
    }

    /// Runs one of the plugin's commands, starting the plugin if needed. The
    /// outcome arrives as [`HostEvent::CommandFinished`].
    pub fn run_command(&mut self, plugin: &str, params: CommandRunParams) {
        self.send(Cmd::To {
            plugin: plugin.to_owned(),
            msg: Msg::Run(params),
        });
    }

    /// Starts the plugin now (`startup = true`, or a filetype it handles).
    pub fn activate(&mut self, plugin: &str) {
        self.send(Cmd::To {
            plugin: plugin.to_owned(),
            msg: Msg::Activate,
        });
    }

    /// Sends a notification (`ui/key`, `ui/closed`) to `plugin` if it is
    /// running. A plugin that is not running misses it: it is never started
    /// for a notification.
    pub fn notify(&mut self, plugin: &str, method: &'static str, params: Value) {
        self.send(Cmd::To {
            plugin: plugin.to_owned(),
            msg: Msg::Notify { method, params },
        });
    }

    /// Sets the events a plugin receives besides its activation events
    /// (`editor/subscribe`).
    pub fn set_subscription(&mut self, plugin: &str, events: BTreeSet<String>) {
        self.send(Cmd::To {
            plugin: plugin.to_owned(),
            msg: Msg::Subscribe(events),
        });
    }

    /// Lets a quarantined (or backing-off) plugin start again.
    pub fn reset(&mut self, plugin: &str) {
        self.send(Cmd::To {
            plugin: plugin.to_owned(),
            msg: Msg::Reset,
        });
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
    /// activates on or subscribed to `event`. Does nothing when
    /// [`PluginHost::wants_event`] is false.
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
                tracing::warn!(target: "ruvi::plugin", "plugins did not stop in time");
            }
        }
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod long_call_tests {
    use super::*;

    #[test]
    fn only_calls_that_wait_for_the_user_get_the_long_timeout() {
        assert!(method_is_long(methods::PACKAGES_RUN));
        for m in [
            methods::PACKAGES_LIST,
            methods::EDITOR_EDIT,
            methods::UI_OPEN,
        ] {
            assert!(!method_is_long(m), "{m}");
        }
    }
}
