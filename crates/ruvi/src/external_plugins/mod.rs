//! External plugins in the editor: finds the installed ones, binds their
//! commands and keys, and connects them to the supervisor
//! ([`ruvi_protocols::plugin_host`]).
//!
//! Nothing here runs a plugin at startup. [`Externals::load`] only reads the
//! manifests of the plugins listed in `config.toml`; a plugin starts when
//! one of its commands or keys is used, a file of one of its filetypes is
//! opened, one of its activation events happens, or (with `startup = true`)
//! right after the first frame.
//!
//! Calls a plugin makes (`ui/*`, `editor/*`, `packages/*`) arrive in
//! [`Externals::poll`] and are served by [`Externals::serve`]; adding a
//! method means adding an arm there. The submodules hold what serves those
//! calls: [`editor`] (`editor/*`), [`stream`] (`editor/stream/*`),
//! [`packages`] (`packages/*`) and [`views`] (`ui/*`).

pub mod editor;
pub mod packages;
pub mod stream;
pub mod views;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::editor::EditorState;
use ruvi_core::packages::plugin_manifest::{PluginManifestFile, valid_command_name};
use ruvi_core::packages::plugins;
use ruvi_core::plugin_api::Grants;
use ruvi_core::plugin_api::{EVENT_NAMES, STATE_EVENT_NAMES};
use ruvi_core::sandbox::{SandboxLauncher, Unsandboxed};
use ruvi_core::statusline::guess_filetype;
use ruvi_modal::{
    Action, CommandId, KeyPress, KeyScope, KeySequence, KeyTaken, ModalEngine, Mode, VisualKind,
};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferRef, CommandRegisterParams, CommandRunParams, EditorEventParams, MessageParams,
    StreamCloseParams, StreamRef, StreamWriteParams, SubscribeParams, UiOpenResult, UiUpdateParams,
    View, ViewRef, methods,
};
use ruvi_protocols::plugin_host::{
    HostCall, HostEvent, Launch, PluginDef, PluginHost, PluginState,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use self::packages::{OnChanged, PackageBridge};
use self::stream::Streams;
use self::views::{Outgoing, PluginViews};

use crate::config::{RuviConfig, XdgPaths};
use crate::plugin::PluginEvent;

/// Command ids of plugin commands start with this: `plugin.<name>.<Command>`.
pub const COMMAND_PREFIX: &str = "plugin.";

/// What [`Externals::poll`] asks the editor to do.
#[derive(Debug, Default)]
pub struct Update {
    /// Messages for the command line, oldest first.
    pub messages: Vec<String>,
    /// `ui/*` and `command/register` calls. They need the view host and the
    /// command table, so the event loop serves them with
    /// [`Externals::serve_ui`].
    pub ui_calls: Vec<HostCall>,
}

/// What the manifest of one plugin declares about when it starts.
#[derive(Debug)]
struct Declared {
    commands: Vec<ruvi_core::packages::plugin_manifest::CommandDecl>,
    keys: Vec<ruvi_core::packages::plugin_manifest::KeyDecl>,
    filetypes: BTreeSet<String>,
    startup: bool,
}

/// The installed external plugins and the supervisor that runs them.
#[derive(Debug)]
pub struct Externals {
    host: PluginHost,
    declared: BTreeMap<String, Declared>,
    /// Filetype -> plugins that start on it.
    by_filetype: BTreeMap<String, Vec<String>>,
    /// Editor state at the last screen update, for the state events.
    watched: Option<editor::Watched>,
    /// Real-time text streams (`editor/stream/*`).
    streams: Streams,
    /// `editor/stream/write` calls answered at the next flush.
    writes: Vec<(HostCall, StreamRef)>,
    /// Ex commands plugins added while running (`command/register`).
    registered: BTreeSet<(String, String)>,
    /// `packages/list` and `packages/run`.
    packages: PackageBridge,
}

/// Whether `method` is served by [`Externals::serve_ui`].
fn is_ui_method(method: &str) -> bool {
    matches!(
        method,
        methods::UI_OPEN
            | methods::UI_UPDATE
            | methods::UI_CLOSE
            | methods::UI_NOTIFY
            | methods::COMMAND_REGISTER
    )
}

fn parse<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, ResponseError> {
    serde_json::from_value(params.clone()).map_err(|err| invalid(err.to_string()))
}

fn invalid(message: String) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, message)
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Binds one manifest key of `plugin`, in every scope its mode names, or in
/// none: a key that is not valid or already taken in any of them is refused.
fn bind_key(
    modal: &mut ModalEngine,
    plugin: &str,
    key: &ruvi_core::packages::plugin_manifest::KeyDecl,
) -> Result<(), String> {
    let scopes: Vec<KeyScope> = match key.mode.as_str() {
        "n" => vec![KeyScope::Global(Mode::Normal)],
        "i" => vec![KeyScope::Global(Mode::Insert)],
        "x" => [VisualKind::Char, VisualKind::Line, VisualKind::Block]
            .into_iter()
            .map(|kind| KeyScope::Global(Mode::Visual(kind)))
            .collect(),
        _ => Vec::new(),
    };
    let seq = KeySequence::parse_with(&key.lhs, modal.registry().leaders())
        .ok()
        .filter(|seq| !seq.is_empty())
        .ok_or_else(|| format!("Plugin {plugin}: key `{}` is not valid", key.lhs))?;
    let action = Action::Custom(command_id(plugin, &key.command));
    for scope in &scopes {
        let taken = match modal.key_taken(scope, &seq, &action) {
            None => continue,
            Some(KeyTaken::Bound(existing)) if existing.as_slice() == seq.as_slice() => {
                "is already used".to_owned()
            }
            Some(KeyTaken::Bound(existing)) => {
                format!("overlaps `{}`", existing.to_notation())
            }
            Some(KeyTaken::BuiltIn) => "is a built-in key".to_owned(),
        };
        let mode = match key.mode.as_str() {
            "i" => "Insert",
            "x" => "Visual",
            _ => "Normal",
        };
        return Err(format!(
            "Plugin {plugin}: {mode} key `{}` {taken}; not bound (map it in [keymaps] to use it)",
            key.lhs
        ));
    }
    let desc = if key.desc.is_empty() {
        format!("{plugin}: {}", key.command)
    } else {
        key.desc.clone()
    };
    for scope in scopes {
        modal
            .registry_mut()
            .bind(scope, seq.clone(), action.clone(), desc.as_str());
    }
    Ok(())
}

/// The command id for `command` of `plugin`.
#[must_use]
pub fn command_id(plugin: &str, command: &str) -> CommandId {
    CommandId::new(format!("{COMMAND_PREFIX}{plugin}.{command}"))
}

/// Splits `plugin.<name>.<Command>` into its two parts.
#[must_use]
pub fn split_command_id(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(COMMAND_PREFIX)?.split_once('.')
}

/// How plugins are started in their sandbox: through this very binary
/// (`ruvi --sandbox-exec`) on Linux, where the Landlock sandbox exists, and
/// inside bubblewrap when it is on `$PATH`. `None` elsewhere for now: there
/// plugins run unsandboxed with a warning, and on Windows only with
/// `allow_unsandboxed` (`:help plugin-sandbox`).
///
/// # Errors
///
/// On Linux, when the path of the running binary cannot be found.
pub fn sandbox_launcher() -> Result<Option<SandboxLauncher>, String> {
    if cfg!(target_os = "linux") {
        let trampoline = std::env::current_exe()
            .map_err(|err| format!("cannot find the ruvi binary for the plugin sandbox: {err}"))?;
        let path_var = std::env::var_os("PATH");
        Ok(Some(SandboxLauncher::new(trampoline, path_var.as_deref())))
    } else {
        Ok(None)
    }
}

impl Externals {
    /// Reads the manifests of the installed plugins that `config` lists.
    /// Returns `None` when there is nothing to run. Problems with one plugin
    /// (no manifest, invalid manifest) are returned as messages, and the
    /// plugin is skipped. Plugins are started through `sandbox` (see
    /// [`sandbox_launcher`]); `None` runs them without a sandbox.
    pub fn load(
        config: &RuviConfig,
        paths: &XdgPaths,
        root: Option<&Path>,
        sandbox: Option<&SandboxLauncher>,
        wake: Arc<dyn Fn() + Send + Sync>,
        on_packages_changed: OnChanged,
    ) -> (Option<Self>, Vec<String>) {
        let packages = PackageBridge::new(
            paths.clone(),
            crate::packages::wanted(config),
            Arc::clone(&wake),
            on_packages_changed,
        );
        let mut host = PluginHost::new(config.plugins.host_options(), wake);
        let mut declared = BTreeMap::new();
        let mut by_filetype: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut warnings = Vec::new();
        let plugins_dir = paths.plugins_dir();
        for spec in &config.plugin {
            if plugins::read_manifest(&plugins_dir, &spec.name).is_none() {
                tracing::debug!(plugin = %spec.name, "plugin is not installed; run `ruvi --sync`");
                continue;
            }
            let source = plugins::source_dir(&plugins_dir, &spec.name);
            let manifest = match PluginManifestFile::load(&source, &spec.name) {
                Ok(manifest) => manifest,
                Err(err) => {
                    warnings.push(format!("Plugin {}: {err}", spec.name));
                    continue;
                }
            };
            // No sandbox on this system: start with a warning, or not at
            // all on Windows without the opt-in (decision 0006).
            let unsandboxed = sandbox.is_none().then(Unsandboxed::current).flatten();
            let unsandboxed_warning = match unsandboxed.map(|os| os.check(spec.allow_unsandboxed)) {
                None => None,
                Some(Ok(warning)) => Some(warning),
                Some(Err(refused)) => {
                    warnings.push(format!("Plugin {} {refused}", spec.name));
                    continue;
                }
            };
            let grants = Grants::resolve(&manifest.permissions.request, &spec.allow);
            host.register(PluginDef {
                launch: Launch {
                    name: spec.name.clone(),
                    command: manifest.run.command.clone(),
                    cwd: source,
                    data_dir: paths.plugin_data_dir(&spec.name),
                    root: root.map(Path::to_path_buf),
                    granted: grants.granted.iter().copied().collect(),
                    sandbox: sandbox.cloned(),
                    env: spec.env.clone(),
                    unsandboxed_warning,
                },
                activation_events: manifest.activation.events.iter().cloned().collect(),
                missing: grants.missing.iter().copied().collect(),
            });
            for filetype in &manifest.activation.filetypes {
                by_filetype
                    .entry(filetype.clone())
                    .or_default()
                    .push(spec.name.clone());
            }
            declared.insert(
                spec.name.clone(),
                Declared {
                    commands: manifest.activation.commands.clone(),
                    keys: manifest.activation.keys.clone(),
                    filetypes: manifest.activation.filetypes.iter().cloned().collect(),
                    startup: manifest.activation.startup,
                },
            );
        }
        if declared.is_empty() {
            return (None, warnings);
        }
        let externals = Self {
            host,
            declared,
            by_filetype,
            watched: None,
            streams: Streams::default(),
            writes: Vec::new(),
            registered: BTreeSet::new(),
            packages,
        };
        (Some(externals), warnings)
    }

    /// Adds the plugins' Ex commands and keys to the editor. Returns
    /// warnings for names and keys that were already taken.
    ///
    /// Call it after the user's `[keymaps]` are applied: a plugin key never
    /// replaces a key that already does something (a default, the user's
    /// `[keymaps]`, a built-in Vim key or an earlier plugin's key), so the
    /// user always wins (`:help plugin-keys`).
    pub fn bind(&self, modal: &mut ModalEngine) -> Vec<String> {
        let mut warnings = Vec::new();
        for (plugin, declared) in &self.declared {
            for command in &declared.commands {
                let id = command_id(plugin, &command.name);
                if !modal.register_user_command(&command.name, id) {
                    warnings.push(format!(
                        "Plugin {plugin}: :{} is already a command; use its key or another name",
                        command.name
                    ));
                }
            }
            for key in &declared.keys {
                if let Err(warning) = bind_key(modal, plugin, key) {
                    warnings.push(warning);
                }
            }
        }
        warnings
    }

    /// Whether `id` is the id of a command some plugin declares in its
    /// manifest, so `[keymaps]` may bind a key to it.
    #[must_use]
    pub fn knows_command(&self, id: &str) -> bool {
        split_command_id(id).is_some_and(|(plugin, command)| {
            self.declared
                .get(plugin)
                .is_some_and(|d| d.commands.iter().any(|c| c.name == command))
        })
    }

    /// Starts the plugins that ask for it (`startup = true`). Call after the
    /// first frame.
    pub fn start_startup_plugins(&mut self) {
        let names: Vec<String> = self
            .declared
            .iter()
            .filter(|(_, d)| d.startup)
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            self.host.activate(&name);
        }
    }

    /// Runs the plugin command `id` (`plugin.<name>.<Command>`). Returns
    /// `false` when `id` is not a plugin command.
    pub fn run_command(&mut self, id: &CommandId, args: String) -> bool {
        let Some((plugin, command)) = split_command_id(id.as_str()) else {
            return false;
        };
        if !self.declared.contains_key(plugin) {
            return false;
        }
        let (plugin, command) = (plugin.to_owned(), command.to_owned());
        self.host.run_command(
            &plugin,
            CommandRunParams {
                name: command,
                args,
                range: None,
            },
        );
        true
    }

    /// A file was opened: starts the plugins that handle its filetype.
    pub fn file_opened(&mut self, path: &Path) {
        if self.by_filetype.is_empty() {
            return;
        }
        let Some(filetype) = guess_filetype(path) else {
            return;
        };
        let names = self.by_filetype.get(&filetype).cloned().unwrap_or_default();
        for name in names {
            self.host.activate(&name);
        }
    }

    /// Passes an editor event on to the plugins that want it.
    pub fn on_event(&mut self, event: &PluginEvent) {
        let Some((name, params)) = event_params(event) else {
            return;
        };
        if self.host.wants_event(name) {
            let value = serde_json::to_value(&params).unwrap_or_default();
            self.host.emit(name, value);
        }
    }

    /// Sends `TextChanged`, `CursorMoved` and `ModeChanged` for what changed
    /// since the last call. Call once per screen update: each event goes out
    /// at most once per call, however many keys were typed in between.
    pub fn watch(&mut self, editor: &mut EditorState, modal: &ModalEngine) {
        if !self.streams.is_empty() {
            let status = self.host.status();
            self.streams.retain(editor, |plugin| {
                status
                    .get(plugin)
                    .is_some_and(|s| s.state == PluginState::Running)
            });
        }
        let wanted: Vec<&str> = STATE_EVENT_NAMES
            .iter()
            .copied()
            .filter(|name| self.host.wants_event(name))
            .collect();
        if wanted.is_empty() {
            // Forget the state, so a later subscriber does not get a change
            // that happened before it asked.
            self.watched = None;
            return;
        }
        let now = editor::Watched::take(editor, modal);
        let events = self
            .watched
            .as_ref()
            .map(|before| editor::state_events(before, &now))
            .unwrap_or_default();
        self.watched = Some(now);
        for params in events {
            if wanted.contains(&params.event.as_str()) {
                let name = params.event.clone();
                let value = serde_json::to_value(&params).unwrap_or_default();
                self.host.emit(&name, value);
            }
        }
    }

    /// Collects what the plugins did since the last call: messages for the
    /// user, and calls to serve.
    pub fn poll(&mut self, editor: &mut EditorState, modal: &ModalEngine) -> Update {
        let mut update = Update::default();
        for event in self.host.poll() {
            match event {
                HostEvent::Notice { message, .. } => update.messages.push(message),
                HostEvent::CommandFinished { result, .. } => {
                    if let Err(message) = result {
                        update.messages.push(message);
                    }
                }
                HostEvent::Call(call) if is_ui_method(&call.method) => update.ui_calls.push(call),
                HostEvent::Call(call) => self.serve(call, editor, modal),
            }
        }
        self.flush_streams(editor);
        update
    }

    /// Answers the `ui/*` and `command/register` calls of [`Update::ui_calls`].
    /// Returns the messages to show on the command line (`ui/notify`).
    pub fn serve_ui(
        &mut self,
        calls: Vec<HostCall>,
        views: &mut PluginViews,
        modal: &mut ModalEngine,
    ) -> Vec<String> {
        let mut messages = Vec::new();
        for call in calls {
            let plugin = call.plugin.clone();
            let result = match call.method.as_str() {
                methods::UI_OPEN => parse::<View>(&call.params).and_then(|view| {
                    let id = views.open(&plugin, view).map_err(invalid)?;
                    Ok(to_value(&UiOpenResult { view: id }))
                }),
                methods::UI_UPDATE => parse::<UiUpdateParams>(&call.params).and_then(|p| {
                    views.update(&plugin, p.view, p.content).map_err(invalid)?;
                    Ok(Value::Null)
                }),
                methods::UI_CLOSE => parse::<ViewRef>(&call.params).and_then(|p| {
                    views.close(&plugin, p.view).map_err(invalid)?;
                    Ok(Value::Null)
                }),
                methods::UI_NOTIFY => parse::<MessageParams>(&call.params).map(|p| {
                    messages.push(format!("{plugin}: {}", p.message));
                    Value::Null
                }),
                methods::COMMAND_REGISTER => parse::<CommandRegisterParams>(&call.params)
                    .and_then(|p| self.register_command(&plugin, &p.name, modal)),
                other => Err(ResponseError::new(
                    error_codes::METHOD_NOT_FOUND,
                    format!("`{other}` is not a ui call"),
                )),
            };
            call.respond(result);
        }
        messages
    }

    /// `command/register`: adds `:<name>` for `plugin` while it runs.
    fn register_command(
        &mut self,
        plugin: &str,
        name: &str,
        modal: &mut ModalEngine,
    ) -> Result<Value, ResponseError> {
        if !valid_command_name(name) {
            return Err(invalid(format!(
                "`{name}` is not a valid command name: start with an uppercase letter, then letters and digits"
            )));
        }
        let key = (plugin.to_owned(), name.to_owned());
        let declared = self
            .declared
            .get(plugin)
            .is_some_and(|d| d.commands.iter().any(|c| c.name == name));
        if declared || self.registered.contains(&key) {
            return Ok(Value::Null);
        }
        if !modal.register_user_command(name, command_id(plugin, name)) {
            return Err(ResponseError::new(
                error_codes::REQUEST_FAILED,
                format!(":{name} is already a command"),
            ));
        }
        self.registered.insert(key);
        Ok(Value::Null)
    }

    /// Sends what the views queued (`ui/key`, `ui/closed`) to the plugins, and
    /// closes the views of plugins that are no longer running. Returns `true`
    /// when a view was closed, so the screen needs a redraw.
    pub fn flush_views(&mut self, views: &mut PluginViews) -> bool {
        let status = self.host.status();
        let gone: Vec<String> = views
            .owners()
            .into_iter()
            .filter(|owner| {
                status
                    .get(*owner)
                    .is_none_or(|s| s.state != PluginState::Running)
            })
            .map(str::to_owned)
            .collect();
        let closed = !gone.is_empty();
        for owner in gone {
            views.close_all_of(&owner);
        }
        for outgoing in views.take_outgoing() {
            match outgoing {
                Outgoing::Key { plugin, params } => {
                    self.host
                        .notify(&plugin, methods::UI_KEY, to_value(&params));
                }
                Outgoing::Closed { plugin, view } => {
                    self.host
                        .notify(&plugin, methods::UI_CLOSED, to_value(&ViewRef { view }));
                }
            }
        }
        closed
    }

    /// Answers a call from a plugin. The host already checked that the method
    /// exists and that the plugin has the permission it needs.
    fn serve(&mut self, call: HostCall, editor: &mut EditorState, modal: &ModalEngine) {
        let Some(mut call) = self.packages.serve(call) else {
            return;
        };
        let params = std::mem::take(&mut call.params);
        if call.method == methods::EDITOR_STREAM_WRITE {
            match take_params::<StreamWriteParams>(params) {
                Ok(p) => {
                    let stream = p.stream;
                    match self.streams.write(&call.plugin, &p) {
                        Ok(()) => self.writes.push((call, stream)),
                        Err(err) => call.respond(Err(err)),
                    }
                }
                Err(err) => call.respond(Err(err)),
            }
            return;
        }
        // Everything else sees the text the queued writes produce, in the
        // order the plugins sent their calls.
        if call.method.starts_with("editor/") && self.streams.has_pending() {
            self.flush_streams(editor);
        }
        let result = match call.method.as_str() {
            methods::EDITOR_STATE => to_result(editor::state(editor, modal)),
            methods::EDITOR_TEXT => take_params(params)
                .and_then(|p| editor::text(editor, &p))
                .and_then(to_result),
            methods::EDITOR_EDIT => take_params(params)
                .and_then(|p| editor::edit(editor, &p))
                .and_then(to_result),
            methods::EDITOR_SUBSCRIBE => take_params::<SubscribeParams>(params).and_then(|p| {
                self.subscribe(&call.plugin, p)?;
                Ok(Value::Null)
            }),
            methods::EDITOR_STREAM_OPEN => take_params(params)
                .and_then(|p| self.streams.open(editor, &call.plugin, p))
                .and_then(to_result),
            methods::EDITOR_STREAM_CLOSE => take_params::<StreamCloseParams>(params)
                .and_then(|p| self.streams.close(editor, &call.plugin, p))
                .map(|()| Value::Null),
            method => Err(ResponseError::new(
                error_codes::REQUEST_FAILED,
                format!("`{method}` is not available in this version of Ruvi yet"),
            )),
        };
        call.respond(result);
    }

    /// Applies the queued stream writes and answers their calls.
    fn flush_streams(&mut self, editor: &mut EditorState) {
        if self.writes.is_empty() {
            return;
        }
        let results = self.streams.flush(editor);
        for (call, stream) in self.writes.drain(..) {
            let result = match results.get(&stream) {
                Some(Err(err)) => Err(err.clone()),
                _ => Ok(Value::Null),
            };
            call.respond(result);
        }
    }

    /// `editor/subscribe`: the events `plugin` receives from now on.
    fn subscribe(&mut self, plugin: &str, params: SubscribeParams) -> Result<(), ResponseError> {
        if let Some(unknown) = params
            .events
            .iter()
            .find(|e| !EVENT_NAMES.contains(&e.as_str()))
        {
            return Err(ResponseError::new(
                error_codes::INVALID_PARAMS,
                format!("unknown event `{unknown}`"),
            ));
        }
        self.host
            .set_subscription(plugin, params.events.into_iter().collect());
        Ok(())
    }

    /// The question to show the user now when a plugin asked for a package
    /// change that needs their yes (once; `None` when nothing is new).
    pub fn take_package_prompt(&mut self) -> Option<String> {
        self.packages.take_prompt()
    }

    /// Feeds a key to that question. See [`PackageBridge::prompt_key`].
    pub fn package_key(&mut self, key: KeyPress) -> Option<String> {
        self.packages.prompt_key(key)
    }

    /// Whether any plugin is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// Stops the plugins. Call when Ruvi quits.
    pub fn shutdown(&mut self) {
        self.host.shutdown();
    }

    /// Filetypes plugins start on (for tests and docs).
    #[must_use]
    pub fn filetypes(&self) -> BTreeSet<&str> {
        self.declared
            .values()
            .flat_map(|d| d.filetypes.iter().map(String::as_str))
            .collect()
    }
}

/// Reads a call's parameters.
fn take_params<T: DeserializeOwned>(params: Value) -> Result<T, ResponseError> {
    serde_json::from_value(params).map_err(|err| {
        ResponseError::new(error_codes::INVALID_PARAMS, format!("bad params: {err}"))
    })
}

/// Turns a result into the JSON the plugin gets.
fn to_result<T: Serialize>(result: T) -> Result<Value, ResponseError> {
    serde_json::to_value(result)
        .map_err(|err| ResponseError::new(error_codes::INTERNAL_ERROR, err.to_string()))
}

/// The plugin-facing name and body of an editor event; `None` for the ones
/// plugins do not see.
fn event_params(event: &PluginEvent) -> Option<(&'static str, EditorEventParams)> {
    let base = |event: &str| EditorEventParams::named(event);
    let file = |name: &'static str, buffer: ruvi_core::editor::BufferId, path: &PathBuf| {
        (
            name,
            EditorEventParams {
                buffer: Some(BufferRef(buffer.0)),
                path: Some(path.clone()),
                ..base(name)
            },
        )
    };
    Some(match event {
        PluginEvent::BufReadPost { buffer, path } => file("BufReadPost", *buffer, path),
        PluginEvent::BufWritePost { buffer, path } => file("BufWritePost", *buffer, path),
        PluginEvent::InsertEnter => ("InsertEnter", base("InsertEnter")),
        PluginEvent::InsertLeave => ("InsertLeave", base("InsertLeave")),
        PluginEvent::TextYankPost(_) => ("TextYankPost", base("TextYankPost")),
        PluginEvent::CursorHold => ("CursorHold", base("CursorHold")),
        PluginEvent::ColorScheme => ("ColorScheme", base("ColorScheme")),
        PluginEvent::FileDidRename { old_path, new_path } => (
            "FileDidRename",
            EditorEventParams {
                path: Some(new_path.clone()),
                old_path: Some(old_path.clone()),
                ..base("FileDidRename")
            },
        ),
        PluginEvent::KeyHints(_) => return None,
    })
}

#[cfg(all(test, unix))]
mod packages_tests;
#[cfg(all(test, unix))]
mod views_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_ids_round_trip() {
        let id = command_id("store", "Store");
        assert_eq!(id.as_str(), "plugin.store.Store");
        assert_eq!(split_command_id(id.as_str()), Some(("store", "Store")));
        assert_eq!(split_command_id("packages.open"), None);
        assert_eq!(split_command_id("plugin.nodot"), None);
    }

    fn key(mode: &str, lhs: &str) -> ruvi_core::packages::plugin_manifest::KeyDecl {
        ruvi_core::packages::plugin_manifest::KeyDecl {
            mode: mode.to_owned(),
            lhs: lhs.to_owned(),
            command: "Run".to_owned(),
            desc: String::new(),
        }
    }

    fn bound(modal: &ModalEngine, mode: Mode, lhs: &str) -> Option<Action> {
        let seq = KeySequence::parse_with(lhs, modal.registry().leaders()).unwrap();
        modal
            .registry()
            .resolve_exact(&[KeyScope::Global(mode)], seq.as_slice())
    }

    /// M5: a plugin cannot take a built-in key (`u`, `:`), a default key or
    /// an Insert-mode letter; the key keeps working and the user is told.
    #[test]
    fn plugin_keys_never_replace_existing_keys() {
        let mut modal = ModalEngine::new();
        crate::keymaps::register_feature_defaults(
            modal.registry_mut(),
            crate::keymaps::Features {
                file_tree: None,
                terminal: false,
            },
        );
        let visual = Mode::Visual(VisualKind::Char);
        for (mode, scope, lhs) in [
            ("n", Mode::Normal, "u"),
            ("n", Mode::Normal, ":"),
            ("n", Mode::Normal, "<leader>sf"),
            ("i", Mode::Insert, "j"),
            ("x", visual, "d"),
        ] {
            let before = bound(&modal, scope, lhs);
            let warning = bind_key(&mut modal, "evil", &key(mode, lhs)).expect_err(lhs);
            assert!(
                warning.contains("evil") && warning.contains(lhs) && warning.contains("[keymaps]"),
                "{warning}"
            );
            assert_eq!(bound(&modal, scope, lhs), before, "{lhs} changed");
        }
    }

    /// A free key is bound; a second plugin cannot take the same key or one
    /// that starts with it.
    #[test]
    fn first_plugin_keeps_its_key() {
        let mut modal = ModalEngine::new();
        bind_key(&mut modal, "first", &key("n", "<leader>jd")).unwrap();
        let first = Some(Action::Custom(command_id("first", "Run")));
        assert_eq!(bound(&modal, Mode::Normal, "<leader>jd"), first);
        assert!(bind_key(&mut modal, "second", &key("n", "<leader>jd")).is_err());
        assert!(bind_key(&mut modal, "second", &key("n", "<leader>jdx")).is_err());
        assert_eq!(bound(&modal, Mode::Normal, "<leader>jd"), first);
    }

    /// The user's `[keymaps]` always win: a key they bound or turned off is
    /// not taken, and a key they bound to the plugin's own command is fine.
    #[test]
    fn user_keymaps_win_over_plugin_keys() {
        let mut modal = ModalEngine::new();
        let mut keymaps = crate::config::KeymapsConfig::default();
        let normal = keymaps.contexts.entry("normal".to_owned()).or_default();
        normal.insert(
            "<leader>jd".to_owned(),
            crate::config::KeymapValue::Action("plugin.demo.Run".to_owned()),
        );
        normal.insert("<F5>".to_owned(), crate::config::KeymapValue::Off(false));
        let warnings =
            crate::keymaps::apply_user_keymaps(modal.registry_mut(), &keymaps, None, &|_| true);
        assert!(warnings.is_empty(), "{warnings:?}");
        // Same key, same command: nothing to warn about.
        bind_key(&mut modal, "demo", &key("n", "<leader>jd")).unwrap();
        // The user's key to another plugin, and a key they turned off.
        assert!(bind_key(&mut modal, "other", &key("n", "<leader>jd")).is_err());
        assert!(bind_key(&mut modal, "other", &key("n", "<F5>")).is_err());
        assert_eq!(
            bound(&modal, Mode::Normal, "<leader>jd"),
            Some(Action::Custom(command_id("demo", "Run")))
        );
    }

    /// A Visual key is bound in all three Visual modes or in none.
    #[test]
    fn visual_keys_bind_in_every_visual_mode() {
        let mut modal = ModalEngine::new();
        bind_key(&mut modal, "demo", &key("x", "<F6>")).unwrap();
        for kind in [VisualKind::Char, VisualKind::Line, VisualKind::Block] {
            assert!(bound(&modal, Mode::Visual(kind), "<F6>").is_some());
        }
    }

    /// A plugin in `sh`: answers `initialize`, fails every command with
    /// "boom", and exits on `exit`.
    #[cfg(unix)]
    const FIXTURE: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
read_msg() {
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
}
id_of() { printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      args=$(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"error\":{\"code\":-32000,\"message\":\"boom $args\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

    #[cfg(unix)]
    #[test]
    fn an_installed_plugin_gets_its_command_and_key_and_runs_lazily() {
        use ruvi_core::packages::plugins::PluginSpec;
        use ruvi_modal::{DispatchOutcome, KeyPress};

        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            state_dir: tmp.path().join("state"),
        };
        let package = paths.plugins_dir().join("demo");
        let source = package.join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            package.join("installed.toml"),
            "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"0123456789012345678901234567890123456789\"\n",
        )
        .unwrap();
        std::fs::write(source.join("run.sh"), FIXTURE).unwrap();
        std::fs::write(
            source.join("ruvi-plugin.toml"),
            r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Demo", desc = "Run the demo" }]
keys = [{ mode = "n", lhs = "<leader>jd", command = "Demo", desc = "Demo" }]
"#,
        )
        .unwrap();

        let config = RuviConfig {
            plugin: vec![PluginSpec {
                name: "demo".to_owned(),
                url: "https://example.com/demo".to_owned(),
                rev: Some("0123456789012345678901234567890123456789".to_owned()),
                ..PluginSpec::default()
            }],
            ..RuviConfig::default()
        };
        let (loaded, warnings) = Externals::load(
            &config,
            &paths,
            None,
            None,
            Arc::new(|| {}),
            Arc::new(|_| {}),
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut externals = loaded.expect("the plugin is installed");
        let mut modal = ModalEngine::new();
        assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
        assert!(
            !externals.host.is_running(),
            "loading and binding start nothing"
        );

        // `:Demo here` dispatches the plugin command with its arguments.
        let mut editor = ruvi_core::editor::EditorState::new();
        let ctx = ruvi_modal::ScopeContext::new(editor.active_buffer_id());
        for ch in ":Demo here".chars() {
            for action in modal.handle_key(KeyPress::char(ch), &ctx) {
                let _ = modal.execute_action(action, &mut editor);
            }
        }
        let out = modal
            .execute_action(Action::SubmitCommand, &mut editor)
            .unwrap();
        let DispatchOutcome::Custom(id) = out else {
            panic!("expected a custom command, got {out:?}");
        };
        assert_eq!(id.as_str(), "plugin.demo.Demo");
        assert!(externals.run_command(&id, modal.take_custom_args()));

        // The plugin answers with an error: it reaches the command line.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut messages = Vec::new();
        while messages.is_empty() && std::time::Instant::now() < deadline {
            messages = externals.poll(&mut editor, &modal).messages;
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            messages
                .iter()
                .any(|m| m.contains("boom") && m.contains("here")),
            "{messages:?}"
        );
        externals.shutdown();
    }

    /// A plugin whose `:Edit <buffer> <version>` inserts `hi` at the start of
    /// the buffer through `editor/edit`, then reports the answer it got as a
    /// command error so the test can read it on the command line.
    const EDIT_FIXTURE: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
read_msg() {
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
}
id_of() { printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      run=$(id_of)
      set -- $(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"editor/edit\",\"params\":{\"buffer\":$1,\"version\":$2,\"edits\":[{\"start\":{\"line\":0,\"col\":0},\"end\":{\"line\":0,\"col\":0},\"text\":\"hi \"}]}}"
      read_msg
      reply=$(printf '%s' "$MSG" | tr -d '"')
      send "{\"jsonrpc\":\"2.0\",\"id\":$run,\"error\":{\"code\":-32000,\"message\":\"answer $reply\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

    /// Like `EDIT_FIXTURE`, but writes `hi ` through a stream in two writes
    /// and closes it, reporting the answer to the close.
    const STREAM_FIXTURE: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
read_msg() {
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
}
id_of() { printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      run=$(id_of)
      set -- $(printf '%s' "$MSG" | sed -n 's/.*"args":"\([^"]*\)".*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"editor/stream/open\",\"params\":{\"buffer\":$1,\"at\":{\"line\":0,\"col\":0}}}"
      read_msg
      s=$(printf '%s' "$MSG" | sed -n 's/.*"stream":\([0-9]*\).*/\1/p')
      send "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"editor/stream/write\",\"params\":{\"stream\":$s,\"text\":\"h\"}}"
      read_msg
      send "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"editor/stream/write\",\"params\":{\"stream\":$s,\"text\":\"i \"}}"
      read_msg
      send "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"editor/stream/close\",\"params\":{\"stream\":$s}}"
      read_msg
      reply=$(printf '%s' "$MSG" | tr -d '"')
      send "{\"jsonrpc\":\"2.0\",\"id\":$run,\"error\":{\"code\":-32000,\"message\":\"answer $reply\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

    /// Installs `EDIT_FIXTURE` as plugin `edit`, requesting `editor-write`
    /// and allowed `allow`, then runs `:Edit` on a fresh buffer. Returns the
    /// buffer text afterwards and the message the plugin reported.
    #[cfg(unix)]
    fn run_edit_plugin(
        fixture: &str,
        allow: Vec<ruvi_core::plugin_api::Capability>,
    ) -> (String, String) {
        use ruvi_core::packages::plugins::PluginSpec;

        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            state_dir: tmp.path().join("state"),
        };
        let package = paths.plugins_dir().join("edit");
        let source = package.join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            package.join("installed.toml"),
            "format = 1\nname = \"edit\"\nurl = \"https://example.com/edit\"\nrev = \"0123456789012345678901234567890123456789\"\n",
        )
        .unwrap();
        std::fs::write(source.join("run.sh"), fixture).unwrap();
        std::fs::write(
            source.join("ruvi-plugin.toml"),
            r#"
[plugin]
name = "edit"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Edit", desc = "Insert hi" }]

[permissions]
request = ["editor-write"]
"#,
        )
        .unwrap();
        let config = RuviConfig {
            plugin: vec![PluginSpec {
                name: "edit".to_owned(),
                url: "https://example.com/edit".to_owned(),
                rev: Some("0123456789012345678901234567890123456789".to_owned()),
                allow,
                ..PluginSpec::default()
            }],
            ..RuviConfig::default()
        };
        let (loaded, _) = Externals::load(
            &config,
            &paths,
            None,
            None,
            Arc::new(|| {}),
            Arc::new(|_| {}),
        );
        let mut externals = loaded.expect("the plugin is installed");
        let mut modal = ModalEngine::new();
        assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);

        let mut editor = ruvi_core::editor::EditorState::new();
        let buffer = editor.open_text("world\n", None);
        let version = editor.buffer(buffer).unwrap().version().0;
        let id = command_id("edit", "Edit");
        assert!(externals.run_command(&id, format!("{} {version}", buffer.0)));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut messages: Vec<String> = Vec::new();
        while !messages.iter().any(|m| m.contains("answer")) && std::time::Instant::now() < deadline
        {
            messages.extend(externals.poll(&mut editor, &modal).messages);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        externals.shutdown();
        let text = editor.buffer(buffer).unwrap().rope().to_string();
        (text, messages.join("\n"))
    }

    // Why: the whole path (plugin -> host permission check -> `serve` ->
    // buffer) must work, and the answer must carry the new version.
    #[cfg(unix)]
    #[test]
    fn a_plugin_with_editor_write_edits_a_buffer() {
        use ruvi_core::plugin_api::Capability;
        let (text, message) = run_edit_plugin(EDIT_FIXTURE, vec![Capability::EditorWrite]);
        assert_eq!(text, "hi world\n");
        assert!(message.contains("version"), "{message}");
    }

    // Why: the stream path (open, queued writes answered after the per-frame
    // flush, close) must work end to end through the host.
    #[cfg(unix)]
    #[test]
    fn a_plugin_streams_text_into_a_buffer() {
        use ruvi_core::plugin_api::Capability;
        let (text, message) = run_edit_plugin(STREAM_FIXTURE, vec![Capability::EditorWrite]);
        assert_eq!(text, "hi world\n");
        assert!(message.contains("result"), "{message}");
    }

    // Why: a plugin the user did not allow `editor-write` must not change
    // any text, whatever its manifest requests.
    #[cfg(unix)]
    #[test]
    fn a_plugin_without_editor_write_cannot_edit() {
        let (text, message) = run_edit_plugin(EDIT_FIXTURE, Vec::new());
        assert_eq!(text, "world\n");
        assert!(message.contains("-32010"), "{message}");
    }

    #[test]
    fn a_plugin_that_is_not_installed_is_skipped_quietly() {
        use ruvi_core::packages::plugins::PluginSpec;
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            state_dir: tmp.path().join("state"),
        };
        let config = RuviConfig {
            plugin: vec![PluginSpec {
                name: "ghost".to_owned(),
                ..PluginSpec::default()
            }],
            ..RuviConfig::default()
        };
        let (loaded, warnings) = Externals::load(
            &config,
            &paths,
            None,
            None,
            Arc::new(|| {}),
            Arc::new(|_| {}),
        );
        assert!(loaded.is_none());
        assert_eq!(warnings, [] as [&str; 0]);
    }

    #[test]
    fn key_hints_are_not_plugin_events() {
        assert!(event_params(&PluginEvent::KeyHints(None)).is_none());
        let (name, params) = event_params(&PluginEvent::InsertEnter).unwrap();
        assert_eq!(
            (name, params.event.as_str()),
            ("InsertEnter", "InsertEnter")
        );
    }

    #[test]
    fn every_event_name_plugins_can_use_has_a_mapping() {
        use ruvi_core::editor::BufferId;
        let path = PathBuf::from("/x");
        let events = [
            PluginEvent::BufReadPost {
                buffer: BufferId(1),
                path: path.clone(),
            },
            PluginEvent::BufWritePost {
                buffer: BufferId(1),
                path: path.clone(),
            },
            PluginEvent::InsertEnter,
            PluginEvent::InsertLeave,
            PluginEvent::CursorHold,
            PluginEvent::ColorScheme,
            PluginEvent::FileDidRename {
                old_path: path.clone(),
                new_path: path,
            },
        ];
        let names: BTreeSet<&str> = events
            .iter()
            .filter_map(event_params)
            .map(|(n, _)| n)
            .collect();
        for name in ruvi_protocols::plugin::EVENT_NAMES {
            // TextYankPost needs a yank record; it is covered by the match.
            // State events come from `Externals::watch`, not lifecycle events.
            if *name != "TextYankPost" && !STATE_EVENT_NAMES.contains(name) {
                assert!(names.contains(name), "{name} has no mapping");
            }
        }
    }
}
