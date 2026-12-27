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
//! [`packages`] (`packages/*`), [`views`] (`ui/*`), and `host_ui`
//! (`ui/confirm`, `ui/flow/*`, `review/*`, `tab/open`, `editor/open`).

mod arrivals;
mod browser;
mod chat_actions;
mod chat_images;
mod chat_mirror;
mod chat_tab;
mod commit;
mod complete;
pub(crate) mod confirm;
pub mod diagnostics_set;
mod dispatch;
mod docked;
mod docked_keys;
pub(crate) mod docked_status;
pub mod editor;
pub(crate) mod flow;
mod help_read;
pub(crate) mod home;
mod home_actions;
mod home_draw;
mod home_tab;
mod host_ui;
mod key_hints;
mod keybind;
mod load;
pub(crate) use load::own_files;
mod map_actions;
mod map_cards;
mod map_code;
mod map_marks;
mod map_menu;
mod map_minimap;
mod map_owners;
mod map_pointer;
mod map_read;
mod map_review;
mod map_tab;
mod map_typing;
pub(crate) mod open;
pub mod packages;
pub(crate) mod review;
mod review_actions;
mod review_reasons;
pub(crate) mod review_runs;
pub(crate) mod review_view;
mod right_click;
mod service;
pub(crate) mod sites;
pub mod stream;
pub(crate) mod tabs;
mod ui_loop;
mod view_style;
pub mod views;
mod views_draw;
mod watch;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ruvi_core::editor::EditorState;
use ruvi_core::sandbox::{ProjectRoot, SandboxLauncher};
use ruvi_core::statusline::guess_filetype;
use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{CommandId, CompletionItem, CompletionQuery, ModalEngine};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{CommandRunParams, StreamRef, methods};
use ruvi_protocols::plugin_host::{HostCall, HostEvent, PluginHost, PluginState, PluginStatus};
use serde::Serialize;
use serde_json::Value;

pub(crate) use self::chat_actions::{CLEAR_MARKS, NOTHING_PENDING, PENDING, is_chat_command};
pub(crate) use self::chat_tab::{PendingItem, PendingTarget};
pub(crate) use self::docked::dock_area;
pub(crate) use self::home_actions::is_home_command;
pub use self::host_ui::PluginUi;
pub use self::keybind::{COMMAND_PREFIX, command_id, split_command_id};
pub(crate) use self::map_actions::is_map_command;
use self::packages::PackageBridge;
pub(crate) use self::review_actions::{
    GROUPS as REVIEW_GROUPS, ReviewAt, ReviewCommand, Tally, is_review_command,
};
pub(crate) use self::review_reasons::register_review_commands;
pub(crate) use self::right_click::{MenuRun, Offer};
use self::stream::Streams;
pub use self::ui_loop::UiFlush;

use crate::config::RuviConfig;
#[cfg(test)]
use crate::config::XdgPaths;
use crate::plugin::PluginEvent;

/// The default keys of what plugins show.
pub(crate) const KEY_TABLES: [&[DefaultBinding]; 6] = [
    review_actions::KEYS,
    map_actions::TOGGLE_KEYS,
    map_actions::KEYS,
    map_review::KEYS,
    chat_actions::KEYS,
    home_actions::KEYS,
];

fn invalid(message: impl Into<String>) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, message)
}

fn take_params<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, ResponseError> {
    serde_json::from_value(params).map_err(|err| invalid(format!("bad params: {err}")))
}

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// What [`Externals::poll`] asks the editor to do.
#[derive(Debug, Default)]
pub struct Update {
    /// Messages for the command line, oldest first.
    pub messages: Vec<String>,
    /// `ui/*` and `command/register` calls. They need the view host and the
    /// command table, so the event loop serves them with
    /// [`Externals::serve_ui`].
    pub ui_calls: Vec<HostCall>,
    /// Answers to `command/complete`, for [`ModalEngine::answer_completion`].
    pub completions: Vec<(CompletionQuery, Vec<CompletionItem>)>,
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
    /// `service/start`.
    services: service::ServiceBridge,
    /// Root `editor/open`, `review/propose` and `tab/open` resolve against.
    project: Option<ProjectRoot>,
    /// The site list of each plugin that asks for sites.
    sites: BTreeMap<String, sites::Listed>,
    /// The tables of the last save, once one changed `sites`.
    site_tables: Option<sites::PluginTables>,
    /// Private data directory of each plugin.
    data_dirs: BTreeMap<String, PathBuf>,
    /// The plugins with `project-read`.
    project_readers: BTreeSet<String>,
    /// Dialogs, flows, reviews and tabs the plugins opened.
    ui: PluginUi,
    /// Last editor area `(cols, rows)` known for `home/show`.
    home_viewport: Option<(u16, u16)>,
}

/// How plugins are started in their sandbox: through this very binary
/// (`ruvi --sandbox-exec`) on Linux, where the Landlock sandbox exists, and
/// inside bubblewrap when it is on `$PATH`. `None` elsewhere for now: there
/// plugins run only with `allow_unsandboxed` (`:help plugin-sandbox`).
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
    /// Takes the settings of `config.toml` the plugins' UI uses: the map
    /// tab's minimaps. Called on load and when `config.toml` is reloaded.
    pub fn apply_config(&mut self, config: &RuviConfig) {
        let options = map_minimap::MinimapOptions::of(config);
        self.ui.maps.set_minimap_options(options);
        self.ui.maps.set_motion_options(config);
        self.ui.browser.clone_from(&config.browser);
        self.ui.docked.image_options.clone_from(&config.images);
        self.ui.chats.set_image_options(&config.images);
        self.ui.chats.options = chat_tab::ChatOptions::of(config);
    }

    /// Adds the plugins' Ex commands and keys to the editor. Returns
    /// warnings for names and keys that were already taken.
    ///
    /// Call it after the user's `[keymaps]` are applied: a plugin key never
    /// replaces a key that already does something (a default, the user's
    /// `[keymaps]`, a built-in Vim key or an earlier plugin's key), so the
    /// user always wins (`:help plugin-keys`).
    pub fn bind(&self, modal: &mut ModalEngine) -> Vec<String> {
        let names: Vec<String> = self.declared.keys().cloned().collect();
        self.bind_plugins(modal, &names)
    }

    /// [`Externals::bind`] for the plugins in `names` only, such as the ones
    /// [`Externals::add_installed`] just registered.
    pub fn bind_plugins(&self, modal: &mut ModalEngine, names: &[String]) -> Vec<String> {
        let mut warnings = Vec::new();
        let wanted = self
            .declared
            .iter()
            .filter(|(name, _)| names.contains(name));
        for (plugin, declared) in wanted {
            for command in &declared.commands {
                let user = complete::manifest_command(plugin, command);
                if !modal.register_user_command(&command.name, user) {
                    warnings.push(format!(
                        "Plugin {plugin}: :{} is already a command; use its key or another name",
                        command.name
                    ));
                }
            }
            for key in &declared.keys {
                if let Err(warning) = keybind::bind_key(modal, plugin, key) {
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
    pub fn start_startup_plugins(&mut self, home: Option<&str>, term_size: Option<(u16, u16)>) {
        if let Some((cols, rows)) = term_size {
            self.home_viewport = Some(home::editor_area(cols, rows));
        }
        let names: Vec<String> = self
            .declared
            .iter()
            .filter(|(_, d)| d.startup)
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            self.host.activate(&name);
        }
        if let Some(home) = home {
            self.show_home(home);
        }
    }

    /// Starts the plugin `home` names and asks it to show the home screen
    /// (`home/show`). Ruvi already drew Frame 1, so the home never delays
    /// it. A plugin that is not declared and installed is skipped.
    fn show_home(&mut self, plugin: &str) {
        if !self.declared.contains_key(plugin) {
            tracing::warn!(target: "ruvi::plugin", "home plugin `{plugin}` is not installed");
            return;
        }
        self.ui.home.expect(plugin);
        self.host.activate(plugin);
        let commands = self.declared.values().flat_map(|d| d.commands.iter());
        let params = serde_json::to_value(home::show_params(commands, self.home_viewport))
            .unwrap_or_default();
        self.host.notify(plugin, methods::HOME_SHOW, params);
    }

    /// Updates the known terminal size and re-notifies the active home plugin
    /// when the available editor area changes while the home stays open.
    pub fn resize_home(&mut self, term_cols: u16, term_rows: u16) {
        let area = home::editor_area(term_cols, term_rows);
        if self.home_viewport == Some(area) {
            return;
        }
        self.home_viewport = Some(area);
        let Some(plugin) = self.ui.home.pending_owner().map(str::to_owned) else {
            return;
        };
        let commands = self.declared.values().flat_map(|d| d.commands.iter());
        let params =
            serde_json::to_value(home::show_params(commands, Some(area))).unwrap_or_default();
        self.host.notify(&plugin, methods::HOME_SHOW, params);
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
        let Some((name, params)) = dispatch::event_params(event) else {
            return;
        };
        if self.host.wants_event(name) {
            let value = serde_json::to_value(&params).unwrap_or_default();
            self.host.emit(name, value);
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
                HostEvent::Call(call) if dispatch::is_ui_method(&call.method) => {
                    update.ui_calls.push(call);
                }
                HostEvent::Call(call) => self.serve(call, editor, modal),
                HostEvent::Completed {
                    plugin,
                    params,
                    items,
                } => update
                    .completions
                    .push(complete::answer(&plugin, params, &items)),
            }
        }
        self.flush_streams(editor);
        let news = self.services.poll(&mut self.ui.confirms);
        update.messages.extend(news);
        update
    }

    /// The confirmation dialog to show the user now when a plugin asked for a
    /// package change that needs their yes (once; `None` when nothing is new).
    pub fn take_package_dialog(&mut self) -> Option<ruvi_core::overlays::DialogSnapshot> {
        self.packages.take_dialog()
    }

    /// Applies the user's answer to that dialog. See [`PackageBridge::answer_dialog`].
    pub fn answer_package_dialog(&mut self, allow: bool) -> Option<String> {
        self.packages.answer_dialog(allow)
    }

    /// Whether any plugin is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// Status of every registered external plugin (for `:plugins`). Never blocks.
    #[must_use]
    pub fn status(&self) -> BTreeMap<String, PluginStatus> {
        self.host.status()
    }

    /// Stops and starts one plugin, or every plugin that ran when `name` is
    /// `None`; crashes before it are forgotten. Never blocks the editor thread.
    pub fn restart_plugin(&mut self, name: Option<&str>) -> String {
        if let Some(plugin) = name {
            if !self.declared.contains_key(plugin) {
                return format!("Unknown plugin: {plugin}");
            }
            self.host.reset(plugin);
            self.host.activate(plugin);
            return format!("Restarting plugin {plugin}");
        }
        if self.declared.is_empty() {
            return "No external plugins configured".to_owned();
        }
        let statuses = self.host.status();
        let ran = |name: &str| {
            let status = statuses.get(name);
            status.is_some_and(|status| status.state != PluginState::Idle)
        };
        let plugins = self.declared.iter();
        let names: Vec<&str> = plugins
            .filter(|(name, declared)| declared.startup || ran(name))
            .map(|(name, _)| name.as_str())
            .collect();
        for plugin in &names {
            self.host.reset(plugin);
            self.host.activate(plugin);
        }
        if names.is_empty() {
            return "No plugin is running".to_owned();
        }
        format!("Restarting {}", names.join(", "))
    }

    /// Root of the active tab when a plugin opened it with `tab/open` (for
    /// example an agent's git worktree); `None` on an ordinary tab.
    #[must_use]
    pub fn active_tab_root(&self, editor: &EditorState) -> Option<&Path> {
        self.ui
            .tabs
            .get(editor.active_tab_id())
            .map(|ctx| ctx.root.as_path())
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

#[cfg(all(test, unix))]
mod complete_tests;
#[cfg(all(test, unix))]
pub(crate) mod home_e2e_tests;
#[cfg(all(test, unix))]
mod integration_tests;
#[cfg(all(test, unix))]
mod packages_tests;
#[cfg(all(test, unix))]
mod plugin_ui_tests;
#[cfg(all(test, unix))]
mod restart_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod views_tests;
