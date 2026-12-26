//! Applying `config.toml` while Ruvi runs (hot reload).
//!
//! The file is watched (see `ruvi_core::watcher`) and read again when it is
//! saved. A file that cannot be read at all keeps the running config and shows
//! the reason; a section with a bad value is dropped and the rest applied (the
//! same recovery as at startup, `config/report.rs`).
//!
//! Everything cheap to change takes effect at once. What would mean starting or
//! stopping a process, or what the running plugins were built from, keeps its
//! old value and is named in the message (`restart to apply: ...`); see
//! [`pin_running`]. `:help config-reload` lists them.

use std::collections::BTreeMap;
use std::time::Duration;

use ruvi_core::packages::plugins::{self, PluginSpec};
use ruvi_modal::KeymapRegistry;

use crate::config::report::Reload;
use crate::*;

/// Shown after a reload that changed something and had no problem to report.
const RELOADED_MESSAGE: &str = "config.toml reloaded";

/// Introduces the options that need a restart in the message.
const RESTART_NOTE: &str = "restart to apply";

/// What the reload needs to remember from startup.
pub(crate) struct ConfigReload {
    /// The keys before the user's `[keymaps]` were applied, so a reload can
    /// start from them again and drop a key the user removed.
    keymap_baseline: KeymapRegistry,
    /// Shared non-blocking LSP/plugin status readers for Ex completion.
    lifecycle_sources: cmdline_completion::LifecycleSources,
}

impl ConfigReload {
    /// Remembers `keymap_baseline`, the registry with only the built-in keys.
    pub(crate) fn new(keymap_baseline: KeymapRegistry) -> Self {
        Self {
            keymap_baseline,
            lifecycle_sources: cmdline_completion::LifecycleSources::default(),
        }
    }

    pub(crate) const fn lifecycle_sources(&self) -> &cmdline_completion::LifecycleSources {
        &self.lifecycle_sources
    }

    pub(crate) fn set_lsp_source(&self, provider: cmdline_completion::LspStatusProvider) {
        self.lifecycle_sources.set_lsp(Some(provider));
    }

    pub(crate) fn set_plugins_source(&self, provider: cmdline_completion::PluginStatusProvider) {
        self.lifecycle_sources.set_plugins(Some(provider));
    }
}

/// Attaches the `:` command-line completer and its settings to `modal`.
pub(crate) fn install_cmdline_completion(
    config: &RuviConfig,
    modal: &mut ModalEngine,
    sources: Option<&cmdline_completion::LifecycleSources>,
) {
    let completer = config.cmdline_completion.enabled.then(|| {
        let ex = sources.map_or_else(cmdline_completion::ExCompleter::new, |s| {
            cmdline_completion::ExCompleter::with_lifecycle(s.clone())
        });
        std::sync::Arc::new(ex) as std::sync::Arc<dyn ruvi_modal::CmdlineCompleter>
    });
    modal.set_cmdline_completion(
        completer,
        ruvi_modal::CmdlineCompletionSettings {
            enabled: config.cmdline_completion.enabled,
            max_items: config.cmdline_completion.max_items,
            visible_rows: config.cmdline_completion.visible_rows,
            min_chars: config.cmdline_completion.min_chars,
        },
    );
}

/// Starts LSP sync (when enabled) and connects live LSP and plugin candidate
/// providers to `modal`'s `ExCompleter`.
pub(crate) fn start_lsp_and_wire(
    config: &RuviConfig,
    trusted_roots: TrustedRoots,
    event_tx: &mpsc::SyncSender<AppEvent>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    if let Some(ext) = services.externals.as_ref() {
        services
            .config_reload
            .set_plugins_source(ext.status_provider());
    }
    if config.lsp
        && let Some(paths) = services.xdg_paths.clone()
    {
        let wake_tx = event_tx.clone();
        let wake: ruvi_protocols::lsp::sync::Waker = Arc::new(move || {
            // A full queue already holds a wakeup.
            let _ = wake_tx.try_send(AppEvent::Tick);
        });
        services.lsp = lsp::sync::LspSync::start(paths, trusted_roots, wake);
        if let Some(lsp) = services.lsp.as_mut() {
            services.config_reload.set_lsp_source(lsp.status_provider());
            lsp.sync(editor, false);
        }
    }
    install_cmdline_completion(
        config,
        modal,
        Some(services.config_reload.lifecycle_sources()),
    );
}

/// Gives the editor and the modal engine the settings of `config` that can change at any time.
/// Used at startup and by every reload.
pub(crate) fn apply_live(
    config: &RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    sources: Option<&cmdline_completion::LifecycleSources>,
) {
    editor.set_unnamedplus(config.clipboard == "unnamedplus");
    editor.set_split_options(config.splitright, config.splitbelow);
    modal.set_timeoutlen(config.timeoutlen_duration());
    modal.set_key_hints_enabled(config.which_key);
    install_cmdline_completion(config, modal, sources);
    modal.set_autopairs(config.autopairs);
    modal.set_ai_textobjects(config.textobjects.ai.then_some(config.textobjects.n_lines));
    modal.set_surround(config.surround.enabled.then_some(config.surround.n_lines));
    editor.set_yank_highlight(
        (config.yank_highlight > 0).then(|| Duration::from_millis(config.yank_highlight)),
    );
    editor.set_showtabline(config.showtabline);
    editor.set_tab_close(config.tab_close());
    let hold = Duration::from_millis(config.tab_preview_hold);
    editor.set_preview_word(config.tab_preview_animation, hold);
    editor.set_window_placement(config.windows);
    let mut statusline = editor.statusline_settings().clone();
    statusline.style = config.statusline.style.into();
    statusline.icons = config.have_nerd_font;
    editor.set_statusline_settings(statusline);
    modal.set_search_options(config.to_search_options());
    modal.set_inccommand(config.inccommand_mode());
    modal.set_autoread(config.autoread);
}

/// Copies the options that cannot change while Ruvi runs from `old` into
/// `new`, and returns `(pinned_names, newly_allowed_unsandboxed_plugins)`.
///
/// Enabling `allow_unsandboxed = true` on a declared plugin is allowed during
/// hot-reload so the user does not have to restart Ruvi after opting in.
fn pin_running(new: &mut RuviConfig, old: &RuviConfig) -> (Vec<&'static str>, Vec<String>) {
    let mut pinned = Vec::new();
    macro_rules! pin {
        ($($field:ident),+ $(,)?) => {$(
            if new.$field != old.$field {
                pinned.push(stringify!($field));
                new.$field = old.$field.clone();
            }
        )+};
    }
    // `leader` and `localleader`: the built-in keys were written with them.
    // `file_tree`, `external_terminal`, `have_nerd_font`: built into the
    // plugins and keys registered at startup. `lsp`, `lsp_progress`, `servers`,
    // `treesitter`, `plugin_host`, `home`: processes, installs and startup
    // settings that run once.
    pin!(
        leader,
        localleader,
        have_nerd_font,
        file_tree,
        external_terminal,
        lsp,
        lsp_progress,
        servers,
        treesitter,
    );
    let (newly_allowed, plugin_pinned) = pin_plugins(&mut new.plugin, &old.plugin);
    if plugin_pinned {
        pinned.push("plugin");
    }
    pin!(plugin_host, home);
    (pinned, newly_allowed)
}

/// Reconciles `[plugin.*]` tables across hot-reload. A declared plugin whose
/// only change is `allow_unsandboxed: false -> true` is kept and returned so
/// hot-reload can activate it immediately; all other plugin table edits are
/// pinned to `old` until restart.
fn pin_plugins(
    new: &mut BTreeMap<String, PluginSpec>,
    old: &BTreeMap<String, PluginSpec>,
) -> (Vec<String>, bool) {
    if new == old {
        return (Vec::new(), false);
    }
    let mut newly_allowed = Vec::new();
    let mut plugin_pinned = false;
    let mut reconciled = old.clone();

    for (name, old_spec) in old {
        match new.get(name) {
            Some(new_spec) if new_spec == old_spec => {}
            Some(new_spec) if is_only_unsandboxed_opt_in(old_spec, new_spec) => {
                reconciled.insert(name.clone(), new_spec.clone());
                newly_allowed.push(name.clone());
            }
            _ => {
                plugin_pinned = true;
            }
        }
    }
    if new.keys().any(|name| !old.contains_key(name)) {
        plugin_pinned = true;
    }

    *new = reconciled;
    (newly_allowed, plugin_pinned)
}

/// Returns `true` when `new` differs from `old` only by enabling
/// `allow_unsandboxed = true`.
fn is_only_unsandboxed_opt_in(old: &PluginSpec, new: &PluginSpec) -> bool {
    !old.allow_unsandboxed
        && new.allow_unsandboxed
        && *new
            == PluginSpec {
                allow_unsandboxed: true,
                ..old.clone()
            }
}

/// Activates plugins whose `allow_unsandboxed` flag was just enabled during
/// hot-reload: already-installed ones load and start immediately, while
/// not-yet-installed ones are fetched via background sync.
fn activate_newly_allowed(
    names: &[String],
    paths: &XdgPaths,
    editor: &EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    if names.is_empty() {
        return;
    }
    if !config.home.is_empty()
        && names.iter().any(|n| n == &config.home)
        && !app::plugin_ui::is_working(editor, modal)
    {
        services
            .late_plugins
            .wait_for_home(Some(&config.home), services.externals.as_ref());
    }
    let plugins_dir = paths.plugins_dir();
    let (installed, missing): (Vec<String>, Vec<String>) = names
        .iter()
        .cloned()
        .partition(|name| plugins::read_manifest(&plugins_dir, name).is_some());
    if !installed.is_empty() {
        app::late_plugins::plugins_installed(&installed, editor, modal, config, services);
    }
    if !missing.is_empty() {
        packages::spawn_sync(
            paths.clone(),
            config,
            packages::WhenBusy::Wait,
            services.event_tx.clone(),
            app::services::sync_events(),
        );
    }
}

/// Reads `config.toml` again and applies it. Returns `true` when the screen must be redrawn.
pub(crate) fn reload_config(
    config: &mut RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    frontend: &mut CrosstermFrontend,
    services: &mut RuntimeServices,
) -> bool {
    let Some(paths) = services.xdg_paths.clone() else {
        return false;
    };
    let (mut new, problem) = match RuviConfig::load_for_reload(&paths) {
        Reload::Kept(message) => {
            modal.set_status_message(Some(message));
            return true;
        }
        Reload::Loaded(new, problem) => (*new, problem),
    };
    let (pinned, newly_allowed) = pin_running(&mut new, config);
    if new == *config && problem.is_none() {
        return false;
    }
    let old = std::mem::replace(config, new);
    let theme_warning = apply_changes(&old, config, editor, modal, frontend, services);
    activate_newly_allowed(&newly_allowed, &paths, editor, modal, config, services);
    let keymap_problem = reapply_keymaps(
        config,
        modal,
        &services.config_reload.keymap_baseline,
        services.tree_float,
        services.externals.as_ref(),
    );
    let problem = problem.or(theme_warning);
    modal.set_status_message(Some(message(problem, keymap_problem, &pinned)));
    true
}

/// Applies what differs between `old` and `new` to the running editor;
/// returns the line naming the new theme's incomplete plugin colors.
fn apply_changes(
    old: &RuviConfig,
    new: &RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    frontend: &mut CrosstermFrontend,
    services: &mut RuntimeServices,
) -> Option<String> {
    apply_live(
        new,
        editor,
        modal,
        Some(services.config_reload.lifecycle_sources()),
    );
    services.questions.set_delay(new.question_delay());
    let config_file = services.xdg_paths.as_ref().map(XdgPaths::config_file);
    services.history.configure(
        &new.history,
        config_file.as_deref(),
        &mut services.persistent_state,
    );
    if let Some(ext) = services.externals.as_mut() {
        ext.apply_config(new);
    }
    editor.apply_options_to_all_windows(old.tabstop, &new.to_window_options());
    if old.clipboard != new.clipboard {
        if new.clipboard == "unnamedplus" {
            editor.set_clipboard(Box::new(OsClipboard::new()));
        } else {
            editor.set_clipboard(Box::new(MemoryClipboard::new()));
        }
    }
    if old.theme != new.theme || old.transparent_background != new.transparent_background {
        services.plugin_events.push(PluginEvent::ColorScheme);
        frontend.invalidate_all();
        if let Some(paths) = &services.xdg_paths {
            let warning;
            (services.theme, warning) =
                load_theme_or_default(&new.theme, &paths.themes_dir(), new.transparent_background);
            return warning;
        }
        services.theme =
            crate::theme::builtin_theme_or_default(&new.theme, new.transparent_background);
    }
    None
}

/// Starts the keys again from the built-in ones and applies the new `[keymaps]`
/// and the plugins' keys. Returns the line for the first key that could not be bound.
fn reapply_keymaps(
    config: &RuviConfig,
    modal: &mut ModalEngine,
    baseline: &KeymapRegistry,
    tree: Option<FloatId>,
    externals: Option<&external_plugins::Externals>,
) -> Option<String> {
    *modal.registry_mut() = baseline.clone();
    let mut warnings =
        crate::keymaps::apply_user_keymaps(modal.registry_mut(), &config.keymaps, tree, &|id| {
            externals.is_some_and(|ext| ext.knows_command(id))
        });
    // Plugin keys come after `[keymaps]`, so they never replace the user's keys.
    let plugin_warnings = externals.map(|ext| ext.bind(modal)).unwrap_or_default();
    let first = warnings.first().cloned();
    let more = warnings.len().saturating_sub(1);
    warnings.extend(plugin_warnings);
    for warning in &warnings {
        tracing::warn!("{warning}");
    }
    first.map(|first| match more {
        0 => format!("config.toml: {first}"),
        more => format!("config.toml: {first} (+{more} more, see the log)"),
    })
}

/// The one line shown after a reload: the first problem, or that it worked,
/// and the options that wait for a restart.
fn message(problem: Option<String>, keymap_problem: Option<String>, pinned: &[&str]) -> String {
    let mut line = problem
        .or(keymap_problem)
        .unwrap_or_else(|| RELOADED_MESSAGE.to_owned());
    if !pinned.is_empty() {
        line = format!("{line} ({RESTART_NOTE}: {})", pinned.join(", "));
    }
    line
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
