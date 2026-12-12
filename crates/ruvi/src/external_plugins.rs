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
//! method means adding an arm there.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::packages::plugin_manifest::{PluginManifestFile, valid_command_name};
use ruvi_core::packages::plugins;
use ruvi_core::plugin_api::Grants;
use ruvi_core::statusline::guess_filetype;
use ruvi_modal::{Action, CommandId, KeyScope, ModalEngine, Mode, VisualKind};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferRef, CommandRegisterParams, CommandRunParams, EditorEventParams, MessageParams,
    UiOpenResult, UiUpdateParams, View, ViewRef, methods,
};
use ruvi_protocols::plugin_host::{
    HostCall, HostEvent, Launch, PluginDef, PluginHost, PluginState,
};
use serde_json::Value;

use crate::config::{RuviConfig, XdgPaths};
use crate::plugin::PluginEvent;
use crate::plugins::plugin_views::{Outgoing, PluginViews};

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
    /// Ex commands plugins added while running (`command/register`).
    registered: BTreeSet<(String, String)>,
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

impl Externals {
    /// Reads the manifests of the installed plugins that `config` lists.
    /// Returns `None` when there is nothing to run. Problems with one plugin
    /// (no manifest, invalid manifest) are returned as messages, and the
    /// plugin is skipped.
    pub fn load(
        config: &RuviConfig,
        paths: &XdgPaths,
        root: Option<&Path>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> (Option<Self>, Vec<String>) {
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
            let grants = Grants::resolve(&manifest.permissions.request, &spec.allow);
            host.register(PluginDef {
                launch: Launch {
                    name: spec.name.clone(),
                    command: manifest.run.command.clone(),
                    cwd: source,
                    data_dir: paths.plugin_data_dir(&spec.name),
                    root: root.map(Path::to_path_buf),
                    granted: grants.granted.iter().copied().collect(),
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
            registered: BTreeSet::new(),
        };
        (Some(externals), warnings)
    }

    /// Adds the plugins' Ex commands and keys to the editor. Returns
    /// warnings for names that were already taken.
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
                let id = command_id(plugin, &key.command);
                let scopes: Vec<KeyScope> = match key.mode.as_str() {
                    "n" => vec![KeyScope::Global(Mode::Normal)],
                    "i" => vec![KeyScope::Global(Mode::Insert)],
                    "x" => [VisualKind::Char, VisualKind::Line, VisualKind::Block]
                        .into_iter()
                        .map(|kind| KeyScope::Global(Mode::Visual(kind)))
                        .collect(),
                    _ => Vec::new(),
                };
                let desc = if key.desc.is_empty() {
                    format!("{plugin}: {}", key.command)
                } else {
                    key.desc.clone()
                };
                for scope in scopes {
                    if modal
                        .registry_mut()
                        .bind_notation(scope, &key.lhs, Action::Custom(id.clone()), desc.as_str())
                        .is_err()
                    {
                        warnings.push(format!("Plugin {plugin}: key `{}` is not valid", key.lhs));
                        break;
                    }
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

    /// Collects what the plugins did since the last call: messages for the
    /// user, and calls to serve.
    pub fn poll(&mut self) -> Update {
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
                HostEvent::Call(call) => Self::serve(call),
            }
        }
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
    fn serve(call: HostCall) {
        let error = ResponseError::new(
            error_codes::REQUEST_FAILED,
            format!(
                "`{}` is not available in this version of Ruvi yet",
                call.method
            ),
        );
        call.respond(Err(error));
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

/// The plugin-facing name and body of an editor event; `None` for the ones
/// plugins do not see.
fn event_params(event: &PluginEvent) -> Option<(&'static str, EditorEventParams)> {
    let base = |event: &str| EditorEventParams {
        event: event.to_owned(),
        buffer: None,
        path: None,
        old_path: None,
    };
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
keys = [{ mode = "n", lhs = "<leader>zd", command = "Demo", desc = "Demo" }]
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
        let (loaded, warnings) = Externals::load(&config, &paths, None, Arc::new(|| {}));
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut externals = loaded.expect("the plugin is installed");
        let mut modal = ModalEngine::new();
        assert!(externals.bind(&mut modal).is_empty());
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
            messages = externals.poll().messages;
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
        let (loaded, warnings) = Externals::load(&config, &paths, None, Arc::new(|| {}));
        assert!(loaded.is_none());
        assert!(warnings.is_empty());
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
            if *name != "TextYankPost" {
                assert!(names.contains(name), "{name} has no mapping");
            }
        }
    }
}
