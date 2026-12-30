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

use crate::external_plugins::sites::{PluginTables, same_sites, without_sites};
use crate::features::picker::{self, Picker};
use crate::*;

/// Shown after a reload that changed something and had no problem to report.
const RELOADED_MESSAGE: &str = "config.toml reloaded";

/// Introduces the options that need a restart in the message.
const RESTART_NOTE: &str = "restart to apply";

/// Appended when a plugin with a configured service gained new sites on reload.
const SERVICE_SITES_NOTE: &str = "running services apply added sites on restart";

/// What the reload needs to remember from startup.
pub(crate) struct ConfigReload {
    /// The keys before the user's `[keymaps]` were applied, so a reload can
    /// start from them again and drop a key the user removed.
    keymap_baseline: KeymapRegistry,
    /// The `[plugin.*]` tables of the last save that changed `sites`. The
    /// running config keeps its own (see `pin_plugins`).
    pub(crate) latest_sites: Option<PluginTables>,
}

impl ConfigReload {
    /// Remembers `keymap_baseline`, the registry with only the built-in keys.
    pub(crate) const fn new(keymap_baseline: KeymapRegistry) -> Self {
        Self {
            keymap_baseline,
            latest_sites: None,
        }
    }

    /// Remembers `loaded` when it allows other sites than the last save (at
    /// first, `running`). Returns `(sites_changed, service_sites_added)`.
    fn note_sites(&mut self, running: &PluginTables, loaded: &PluginTables) -> (bool, bool) {
        let known = self.latest_sites.as_ref().unwrap_or(running);
        let changed = !same_sites(known, loaded);
        let service_sites_added = changed && has_added_service_sites(known, loaded);
        if changed {
            self.latest_sites = Some(loaded.clone());
        }
        (changed, service_sites_added)
    }
}

fn has_configured_service(spec: &PluginSpec) -> bool {
    spec.service.is_some() || spec.projects.iter().any(|p| p.service.is_some())
}

fn spec_added_sites(previous: &PluginSpec, loaded: &PluginSpec) -> bool {
    if loaded
        .sites
        .iter()
        .any(|site| !previous.sites.contains(site))
    {
        return true;
    }
    for project in &loaded.projects {
        let Some(new_sites) = &project.sites else {
            continue;
        };
        let prev_sites = previous
            .projects
            .iter()
            .find(|p| p.path == project.path)
            .and_then(|p| p.sites.as_ref())
            .unwrap_or(&previous.sites);
        if new_sites.iter().any(|site| !prev_sites.contains(site)) {
            return true;
        }
    }
    false
}

/// Whether any plugin with a configured service gained new sites in `loaded`
/// compared to `previous`.
fn has_added_service_sites(previous: &PluginTables, loaded: &PluginTables) -> bool {
    loaded.iter().any(|(name, new_spec)| {
        let Some(old_spec) = previous.get(name) else {
            return false;
        };
        (has_configured_service(old_spec) || has_configured_service(new_spec))
            && spec_added_sites(old_spec, new_spec)
    })
}

/// Gives the plugins the sites of the last save.
fn apply_sites(services: &mut RuntimeServices) {
    if let Some(tables) = &services.config_reload.latest_sites
        && let Some(externals) = services.externals.as_mut()
    {
        externals.set_sites(tables);
    }
}

/// Gives the editor and the modal engine the settings of `config` that can change at any time.
/// Used at startup and by every reload.
pub(crate) fn apply_live(config: &RuviConfig, editor: &mut EditorState, modal: &mut ModalEngine) {
    editor.set_unnamedplus(config.clipboard == "unnamedplus");
    editor.set_split_options(config.splitright, config.splitbelow);
    modal.set_timeoutlen(config.timeoutlen_duration());
    modal.set_key_hints_enabled(config.which_key);
    modal.set_cmdline_completion(
        config.cmdline_completion.enabled.then(|| {
            std::sync::Arc::new(cmdline_completion::ExCompleter::new())
                as std::sync::Arc<dyn ruvi_modal::CmdlineCompleter>
        }),
        ruvi_modal::CmdlineCompletionSettings {
            enabled: config.cmdline_completion.enabled,
            max_items: config.cmdline_completion.max_items,
            visible_rows: config.cmdline_completion.visible_rows,
            min_chars: config.cmdline_completion.min_chars,
        },
    );
    modal.set_autopairs(config.autopairs);
    editor.set_syntax_indent(config.syntax_indent);
    modal.set_ai_textobjects(config.textobjects.ai.then_some(config.textobjects.n_lines));
    modal.set_surround(config.surround.enabled.then_some(config.surround.n_lines));
    editor.set_yank_highlight(
        (config.yank_highlight > 0).then(|| Duration::from_millis(config.yank_highlight)),
    );
    editor.set_showtabline(config.showtabline);
    editor.set_tab_close(config.tab_close());
    editor.set_key_hints_panel(config.key_hints_panel());
    let hold = Duration::from_millis(config.tab_preview_hold);
    editor.set_preview_word(config.tab_preview_animation, hold);
    editor.set_window_placement(config.windows);
    editor.set_inlay_hints_default(config.inlay_hints);
    let mut statusline = editor.statusline_settings().clone();
    statusline.style = config.statusline.style.into();
    statusline.icons = config.have_nerd_font;
    editor.set_statusline_settings(statusline);
    modal.set_search_options(config.to_search_options());
    modal.set_inccommand(config.inccommand_mode());
    modal.set_autoread(config.autoread);
    modal.set_confirm_on_ex(config.confirm);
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
    // `treesitter`, `packages`, `plugin_host`, `home`: processes, installs and
    // startup settings that run once.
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
        packages,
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
/// pinned to `old` until restart. `sites` is not one of them: it applies at
/// once ([`apply_sites`]).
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
            Some(new_spec) if without_sites(new_spec) == without_sites(old_spec) => {}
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
        && without_sites(new)
            == without_sites(&PluginSpec {
                allow_unsandboxed: true,
                ..old.clone()
            })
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
            app::package_events::sync_events(),
        );
    }
}

/// Reads `config.toml` again and applies it. Returns `true` when the screen must be redrawn.
pub(crate) fn reload_config(
    config: &mut RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> bool {
    reload_config_with(config, editor, modal, services, || {
        frontend.invalidate_all();
    })
}

/// Inner implementation of [`reload_config`] with an injectable frontend invalidator
/// so unit tests can exercise the full reload path without a terminal.
fn reload_config_with(
    config: &mut RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    invalidate_frontend: impl FnOnce(),
) -> bool {
    let Some(paths) = services.xdg_paths.clone() else {
        return false;
    };
    let (mut new, mut warnings) = match RuviConfig::load_for_reload_warnings(&paths) {
        Err(message) => {
            modal.show_error(message);
            return true;
        }
        Ok(loaded) => loaded,
    };
    let (sites_changed, service_sites_added) = services
        .config_reload
        .note_sites(&config.plugin, &new.plugin);
    apply_sites(services);
    let (pinned, newly_allowed) = pin_running(&mut new, config);
    if new == *config && warnings.is_empty() && pinned.is_empty() && !sites_changed {
        return false;
    }
    let old = std::mem::replace(config, new);
    if let Some(theme_warning) =
        apply_changes(&old, config, editor, modal, services, invalidate_frontend)
    {
        warnings.push(theme_warning);
    }
    activate_newly_allowed(&newly_allowed, &paths, editor, modal, config, services);
    warnings.extend(reapply_keymaps_warnings(
        config,
        modal,
        &services.config_reload.keymap_baseline,
        services.tree_float,
        services.externals.as_ref(),
    ));
    let problem = crate::config::report::summarize_warnings(&warnings);
    modal.set_status_message(Some(reload_message(
        problem,
        None,
        &pinned,
        service_sites_added,
    )));
    true
}

/// Applies what differs between `old` and `new` to the running editor;
/// returns the line naming a theme load fallback or incomplete plugin colors.
fn apply_changes(
    old: &RuviConfig,
    new: &RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    invalidate_frontend: impl FnOnce(),
) -> Option<String> {
    apply_live(new, editor, modal);
    services.questions.set_delay(new.question_delay());
    services.dialog.approve_key = new.approve_key();
    super::side_panel::configure(new, &mut services.plugins);
    let config_file = services.xdg_paths.as_ref().map(XdgPaths::config_file);
    services.history.configure(
        &new.history,
        config_file.as_deref(),
        &mut services.persistent_state,
    );
    if let Some(ext) = services.externals.as_mut() {
        ext.apply_config(new);
    }
    if old.picker_layout != new.picker_layout {
        // One that isn't loaded yet would start with the layout of the start.
        services.plugins.load(picker::PLUGIN_NAME);
        if let Some(picker) = services.plugins.get_mut::<Picker>() {
            picker.set_layout(new.picker_layout);
        }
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
        invalidate_frontend();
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
/// and the plugins' keys. Logs every warning and returns the user-keymap
/// warnings prefixed with `config.toml: `.
fn reapply_keymaps_warnings(
    config: &RuviConfig,
    modal: &mut ModalEngine,
    baseline: &KeymapRegistry,
    tree: Option<FloatId>,
    externals: Option<&external_plugins::Externals>,
) -> Vec<String> {
    *modal.registry_mut() = baseline.clone();
    let user_warnings =
        crate::keymaps::apply_user_keymaps(modal.registry_mut(), &config.keymaps, tree, &|id| {
            externals.is_some_and(|ext| ext.knows_command(id))
        });
    // Plugin keys come after `[keymaps]`, so they never replace the user's keys.
    let plugin_warnings = externals.map(|ext| ext.bind(modal)).unwrap_or_default();
    for warning in user_warnings.iter().chain(&plugin_warnings) {
        log::warn!("{warning}");
    }
    user_warnings
        .into_iter()
        .map(|w| format!("config.toml: {w}"))
        .collect()
}

/// Starts the keys again from the built-in ones and applies the new `[keymaps]`
/// and the plugins' keys. Returns the line for the first key that could not be bound.
#[cfg(test)]
fn reapply_keymaps(
    config: &RuviConfig,
    modal: &mut ModalEngine,
    baseline: &KeymapRegistry,
    tree: Option<FloatId>,
    externals: Option<&external_plugins::Externals>,
) -> Option<String> {
    let warnings = reapply_keymaps_warnings(config, modal, baseline, tree, externals);
    crate::config::report::summarize_warnings(&warnings)
}

/// The one line shown after a reload: the first problem, or that it worked,
/// and the options that wait for a restart.
fn reload_message(
    problem: Option<String>,
    keymap_problem: Option<String>,
    pinned: &[&str],
    service_sites_added: bool,
) -> String {
    let mut notes = Vec::new();
    if !pinned.is_empty() {
        notes.push(format!("{RESTART_NOTE}: {}", pinned.join(", ")));
    }
    if service_sites_added {
        notes.push(SERVICE_SITES_NOTE.to_owned());
    }
    let line = problem
        .or(keymap_problem)
        .unwrap_or_else(|| RELOADED_MESSAGE.to_owned());
    if notes.is_empty() {
        line
    } else {
        format!("{line} ({})", notes.join("; "))
    }
}

#[cfg(test)]
fn message(problem: Option<String>, keymap_problem: Option<String>, pinned: &[&str]) -> String {
    reload_message(problem, keymap_problem, pinned, false)
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
