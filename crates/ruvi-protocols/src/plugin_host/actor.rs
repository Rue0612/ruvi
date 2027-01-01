//! One task per external plugin: lifecycle, crash health, commands and events.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc as async_mpsc, oneshot};

use super::health::{Gate, Health, Verdict};
use super::options::HostOptions;
use super::pulls;
use super::pump::{Pump, pump};
use super::session::Session;
use super::supervisor::{HostEvent, Out, PluginDef, PluginState};
use crate::lsp::connection::Connection;
use crate::plugin::{
    Capability, CommandCompleteParams, CommandCompleteResult, CommandRunParams, MAX_COMPLETE_ITEMS,
    methods,
};
use crate::site_filter::LiveSites;

/// How long Ruvi waits for a `command/complete` answer. Typing never waits:
/// the popup shows the static values at once and adds these when they come.
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) enum Msg {
    Run(CommandRunParams),
    /// `command/complete`, only to a running plugin: never starts it.
    Complete(CommandCompleteParams),
    /// A question about pull requests.
    Pulls(pulls::Question),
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
                format!(
                    "Plugin {name} crashed too often and is turned off (run :pluginrestart {name} to retry)"
                )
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
    async fn running(&mut self) -> Option<Arc<Connection>> {
        let closed = self.live.as_ref()?.session.conn.is_closed();
        if closed {
            self.on_ended().await;
            return None;
        }
        self.live.as_ref().map(|l| Arc::clone(&l.session.conn))
    }

    /// Starts the plugin unless it runs, backing off or quarantined.
    async fn ensure_started(&mut self) -> Result<Arc<Connection>, Refusal> {
        if let Some(conn) = self.running().await {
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
                self.tell_sandbox(sandbox_warning);
                Ok(conn)
            }
            Err(err) => {
                let message = self.crashed(&format!("could not start: {err}"));
                Err(Refusal::Failed(message))
            }
        }
    }

    /// What the plugin asked for and was not given, the first time only.
    fn take_missing(&mut self) -> Option<String> {
        if std::mem::replace(&mut self.told_missing, true) {
            return None;
        }
        let sites = self.def.launch.sites.as_ref().and_then(LiveSites::blocked);
        missing_message(self.name(), &self.def.missing, sites.as_deref())
    }

    /// Starts the plugin for something that has no answer to show, then says
    /// what is missing.
    async fn start_and_tell(&mut self) -> Option<Arc<Connection>> {
        // Failures are already reported; there is no caller to tell.
        let conn = self.ensure_started().await.ok()?;
        if let Some(message) = self.take_missing() {
            self.out.notice(self.name(), message);
        }
        Some(conn)
    }

    /// Tells the user once (not on every restart) that the kernel could not
    /// enforce the whole sandbox.
    fn tell_sandbox(&mut self, warning: Option<String>) {
        let Some(warning) = warning else { return };
        log::warn!(target: "ruvi::plugin", "{}: {warning}", self.name());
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
                    "Plugin {name} {why}; it crashed {crashes} times in a row and is turned off (run :pluginrestart {name} to retry)"
                ),
            ),
        };
        log::warn!(target: "ruvi::plugin", "{message}");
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
    async fn on_ended(&mut self) {
        if let Some(live) = self.live.take() {
            let exceeded = live.session.kill().await;
            self.crashed(exceeded.as_deref().unwrap_or("stopped unexpectedly"));
        }
    }

    async fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Run(params) => self.run_command(params).await,
            Msg::Complete(params) => self.complete(params).await,
            Msg::Pulls(question) => self.ask_about_pulls(question).await,
            Msg::Event { event, params } => self.deliver_event(&event, &params).await,
            Msg::Activate => {
                self.start_and_tell().await;
            }
            Msg::Notify { method, params } => {
                if let Some(conn) = self.running().await {
                    let _ = conn.notify(method, Some(&params));
                }
            }
            Msg::Subscribe(events) => self.subscribe(events),
            Msg::Reset => {
                self.health.reset();
                let name = self.name().to_owned();
                self.out.update(&name, |s| {
                    s.state = PluginState::Idle;
                    s.crashes = 0;
                    s.last_error = None;
                    s.subscribed.clear();
                });
                if let Some(live) = self.live.take() {
                    live.session.shutdown(self.options.shutdown_timeout).await;
                }
            }
            Msg::Ended { generation } => {
                if self
                    .live
                    .as_ref()
                    .is_some_and(|l| l.generation == generation)
                {
                    self.on_ended().await;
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

    /// Replaces what the running plugin subscribed to. One that ended meanwhile
    /// subscribes again when it starts.
    fn subscribe(&mut self, events: BTreeSet<String>) {
        let Some(live) = &mut self.live else { return };
        live.session.subscribed.clone_from(&events);
        self.out
            .update(&self.def.launch.name, |s| s.subscribed = events);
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
        let missing = self.take_missing();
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
                plugin: name.clone(),
                command,
                result,
            });
            // Last: a command's error would take its place on the screen.
            if let Some(message) = missing {
                out.notice(&name, message);
            }
        });
    }

    async fn ask_about_pulls(&mut self, question: pulls::Question) {
        let (name, out) = (self.name().to_owned(), self.out.clone());
        match self.ensure_started().await {
            Ok(conn) => {
                tokio::spawn(pulls::ask(name, conn, question, out));
            }
            Err(refusal) => out.no_answer(&name, question, refusal.message(&name)),
        }
    }

    /// Asks a running plugin for completions. A plugin that is not running,
    /// fails or is too slow answers with no items, so the asker never waits
    /// for an answer that does not come.
    async fn complete(&mut self, params: CommandCompleteParams) {
        let plugin = self.name().to_owned();
        let out = self.out.clone();
        let Some(conn) = self.running().await else {
            out.send(HostEvent::Completed {
                plugin,
                params,
                items: Vec::new(),
            });
            return;
        };
        tokio::spawn(async move {
            let value = serde_json::to_value(&params).unwrap_or(Value::Null);
            let answer = tokio::time::timeout(
                COMPLETE_TIMEOUT,
                conn.request(methods::COMMAND_COMPLETE, Some(value)),
            )
            .await;
            let mut items = match answer {
                Ok(Ok(value)) => serde_json::from_value::<CommandCompleteResult>(value)
                    .map(|r| r.items)
                    .unwrap_or_default(),
                Ok(Err(_)) | Err(_) => Vec::new(),
            };
            items.truncate(MAX_COMPLETE_ITEMS);
            out.send(HostEvent::Completed {
                plugin,
                params,
                items,
            });
        });
    }

    /// Starts the plugin if `event` activates it, and sends it the event if
    /// it may read the editor. Every `editor/event` goes through here.
    async fn deliver_event(&mut self, event: &str, params: &Value) {
        let activates = self.def.activation_events.contains(event);
        let conn = if activates {
            self.start_and_tell().await
        } else {
            let subscribed = self
                .live
                .as_ref()
                .is_some_and(|l| l.session.subscribed.contains(event));
            if subscribed {
                self.running().await
            } else {
                None
            }
        };
        if let Some(conn) = conn
            && self.granted.contains(&Capability::EditorRead)
        {
            let _ = conn.notify(methods::EDITOR_EVENT, Some(params));
        }
    }
}

/// One message for both, so that neither hides the other on the screen.
fn missing_message(name: &str, missing: &[Capability], sites: Option<&str>) -> Option<String> {
    let list = missing
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let permissions = (!missing.is_empty()).then(|| {
        format!(
            "Plugin {name} wants permissions it was not given (add {list} to allow = [...] in its [plugin.{name}] table)"
        )
    });
    let parts: Vec<&str> = permissions
        .iter()
        .map(String::as_str)
        .chain(sites)
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// Tells the user what the filter of `plugin` turned away. It never says how
/// to allow it: the plugin picked that name while running. For a site in its
/// manifest, the message at the start does.
fn tell_refused(sites: &LiveSites, plugin: String, out: Out) {
    sites.on_refused(move |what| {
        let message = format!("Plugin {plugin} tried to reach {what}. Ruvi blocked it");
        log::warn!(target: "ruvi::plugin", "{message}");
        out.notice(&plugin, message);
    });
}

pub(super) async fn actor_main(
    def: PluginDef,
    options: HostOptions,
    mut rx: async_mpsc::UnboundedReceiver<Msg>,
    inbox: async_mpsc::UnboundedSender<Msg>,
    out: Out,
) {
    if let Some(sites) = &def.launch.sites {
        tell_refused(sites, def.launch.name.clone(), out.clone());
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    // Why: two messages at once would leave only the last on the screen.
    #[test]
    fn missing_permissions_and_blocked_sites_are_one_message() {
        let both = missing_message("a", &[Capability::Ui], Some("sites text")).unwrap();
        assert!(both.contains("\"ui\""), "{both}");
        assert!(both.ends_with("\nsites text"), "{both}");
        assert_eq!(
            missing_message("a", &[], Some("sites text")).as_deref(),
            Some("sites text")
        );
        assert_eq!(missing_message("a", &[], None), None);
    }
}
