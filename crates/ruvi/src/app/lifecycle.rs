//! Lifecycle Ex commands (`:Trust`, `:LspInfo`, `:LspRestart`, `:Plugins`,
//! `:PluginRestart`) and their read-only status views.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Instant;

use ruvi_modal::{
    LSP_INFO_COMMAND, LSP_RESTART_COMMAND, LSP_TRUST_COMMAND, PLUGIN_RESTART_COMMAND,
    PLUGINS_INFO_COMMAND,
};
use ruvi_protocols::lsp::sync::LspStatus;
use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

use super::read_only_view::{
    LSP_INFO_FILETYPE, PLUGINS_FILETYPE, open_view, refresh_buffers, refresh_view,
};
use crate::lsp::sync::TrustOutcome;
use crate::*;

const LSP_DISABLED_MESSAGE: &str = "Language servers are turned off (lsp = false)";

/// Whether `cmd` is one of the lifecycle Ex commands handled by this module.
pub(crate) fn is_lifecycle_command(cmd: &str) -> bool {
    matches_cmd(cmd, LSP_TRUST_COMMAND).is_some()
        || cmd == LSP_INFO_COMMAND
        || matches_cmd(cmd, LSP_RESTART_COMMAND).is_some()
        || cmd == PLUGINS_INFO_COMMAND
        || matches_cmd(cmd, PLUGIN_RESTART_COMMAND).is_some()
}

/// Executes a lifecycle Ex command without blocking the editor thread.
pub(crate) fn run_command(
    cmd: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) {
    if let Some(CmdArg(arg)) = matches_cmd(cmd, LSP_TRUST_COMMAND) {
        let outcome = match services.lsp.as_mut() {
            Some(lsp) => lsp.trust_path(editor, arg),
            None => TrustOutcome::Message(LSP_DISABLED_MESSAGE.to_owned()),
        };
        match outcome {
            TrustOutcome::Message(message) => {
                modal.set_status_message(Some(message));
                let text = lsp_info_text(services);
                refresh_view(LSP_INFO_FILETYPE, &text, editor, grid);
            }
            TrustOutcome::Confirm(dialog) => {
                if !services.dialog.open_lsp_trust(editor, dialog)
                    && let Some(lsp) = services.lsp.as_mut()
                {
                    lsp.cancel_pending_prompt();
                }
            }
        }
        return;
    }
    if cmd == LSP_INFO_COMMAND {
        let text = lsp_info_text(services);
        open_view("Language servers", &text, LSP_INFO_FILETYPE, editor, grid);
        return;
    }
    if let Some(CmdArg(arg)) = matches_cmd(cmd, LSP_RESTART_COMMAND) {
        let message = match services.lsp.as_mut() {
            Some(lsp) => lsp.restart(arg),
            None => LSP_DISABLED_MESSAGE.to_owned(),
        };
        modal.set_status_message(Some(message));
        let text = lsp_info_text(services);
        refresh_view(LSP_INFO_FILETYPE, &text, editor, grid);
        return;
    }
    if cmd == PLUGINS_INFO_COMMAND {
        let text = plugins_info_text(services);
        open_view("Plugins", &text, PLUGINS_FILETYPE, editor, grid);
        return;
    }
    if let Some(CmdArg(arg)) = matches_cmd(cmd, PLUGIN_RESTART_COMMAND) {
        let message = match services.externals.as_mut() {
            Some(ext) => ext.restart_plugin(arg),
            None => "No external plugins configured".to_owned(),
        };
        modal.set_status_message(Some(message));
        let text = plugins_info_text(services);
        refresh_view(PLUGINS_FILETYPE, &text, editor, grid);
    }
}

/// Applies the user's answer to an LSP workspace trust dialog, records the
/// status message, and refreshes any open `:LspInfo` buffer in place.
pub(crate) fn answer_trust(
    lsp: &mut lsp::sync::LspSync,
    choice: usize,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
) {
    if let Some(message) = lsp.answer_trust(choice) {
        modal.set_status_message(Some(message));
        let text = format_lsp_info(&lsp.status());
        refresh_buffers(LSP_INFO_FILETYPE, &text, editor);
    }
}

fn lsp_info_text(services: &RuntimeServices) -> String {
    match services.lsp.as_ref() {
        Some(lsp) => format_lsp_info(&lsp.status()),
        None => format!("{LSP_DISABLED_MESSAGE}.\n"),
    }
}

fn plugins_info_text(services: &RuntimeServices) -> String {
    match services.externals.as_ref() {
        Some(ext) if !ext.is_empty() => format_plugins_info(&ext.status(), Instant::now()),
        _ => "No external plugins configured.\n".to_owned(),
    }
}

struct CmdArg<'a>(Option<&'a str>);

/// Matches `base` (no argument) or `"{base} <arg>"`.
fn matches_cmd<'a>(cmd: &'a str, base: &str) -> Option<CmdArg<'a>> {
    if cmd == base {
        return Some(CmdArg(None));
    }
    cmd.strip_prefix(base)
        .and_then(|rest| rest.strip_prefix(' '))
        .map(str::trim)
        .map(|arg| CmdArg((!arg.is_empty()).then_some(arg)))
}

/// Formats `:LspInfo` output for the read-only split buffer.
pub(crate) fn format_lsp_info(status: &LspStatus) -> String {
    let mut out = String::from("# Language Servers\n");
    out.push_str("\nRunning:\n");
    if status.running.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for (key, buffers) in &status.running {
            let noun = if *buffers == 1 { "buffer" } else { "buffers" };
            let _ = writeln!(
                out,
                "  - {}  {}  ({buffers} open {noun})",
                key.name,
                key.root.display()
            );
        }
    }
    if !status.starting.is_empty() {
        out.push_str("\nStarting:\n");
        for key in &status.starting {
            let _ = writeln!(out, "  - {}  {}", key.name, key.root.display());
        }
    }
    if !status.failed.is_empty() {
        out.push_str("\nFailed:\n");
        for (key, err) in &status.failed {
            let _ = writeln!(
                out,
                "  - {}  {}  error: {err}",
                key.name,
                key.root.display()
            );
        }
    }
    if !status.untrusted.is_empty() {
        out.push_str("\nUntrusted:\n");
        for key in &status.untrusted {
            let root = key.root.display();
            let _ = writeln!(out, "  - {}  {root}  (run :Trust {root})", key.name);
        }
    }
    if !status.off_limits.is_empty() {
        out.push_str("\nOff-limits:\n");
        for key in &status.off_limits {
            let _ = writeln!(
                out,
                "  - {}  {}  (plugin data directory)",
                key.name,
                key.root.display()
            );
        }
    }
    out.push_str("\nConfigured:\n");
    if status.configured.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for (name, langs) in &status.configured {
            let _ = writeln!(out, "  - {name}  ({})", langs.join(", "));
        }
    }
    out
}

/// Formats `:Plugins` output for the read-only split buffer.
pub(crate) fn format_plugins_info(
    statuses: &BTreeMap<String, PluginStatus>,
    now: Instant,
) -> String {
    let mut out = String::from("# External Plugins\n\n");
    if statuses.is_empty() {
        out.push_str("(none)\n");
        return out;
    }
    for (name, st) in statuses {
        let state = match st.state {
            PluginState::Idle => "idle".to_owned(),
            PluginState::Starting => "starting".to_owned(),
            PluginState::Running => "running".to_owned(),
            PluginState::Backoff { retry_at } => {
                let secs = retry_at.saturating_duration_since(now).as_secs() + 1;
                format!("backoff (retry in {secs}s)")
            }
            PluginState::Quarantined => {
                format!("quarantined (run :PluginRestart {name})")
            }
        };
        let _ = writeln!(out, "- {name}: {state}  crashes={}", st.crashes);
        if let Some(err) = &st.last_error {
            let _ = writeln!(out, "  last error: {err}");
        }
        if !st.subscribed.is_empty() {
            let events: Vec<&str> = st.subscribed.iter().map(String::as_str).collect();
            let _ = writeln!(out, "  subscribed: {}", events.join(", "));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::time::Duration;

    use ruvi_protocols::lsp::ServerKey;

    use super::*;

    #[test]
    fn lsp_info_lists_servers_by_state() {
        let status = LspStatus {
            configured: vec![("rust_analyzer".into(), vec!["rust".into()])],
            running: vec![(
                ServerKey {
                    name: "rust_analyzer".into(),
                    root: PathBuf::from("/proj"),
                },
                2,
            )],
            starting: vec![ServerKey {
                name: "gopls".into(),
                root: PathBuf::from("/go"),
            }],
            failed: vec![(
                ServerKey {
                    name: "lua_ls".into(),
                    root: PathBuf::from("/lua"),
                },
                "binary not found".into(),
            )],
            untrusted: vec![ServerKey {
                name: "taplo".into(),
                root: PathBuf::from("/other"),
            }],
            off_limits: vec![ServerKey {
                name: "rust_analyzer".into(),
                root: PathBuf::from("/plugin-data/worktree"),
            }],
        };
        let text = format_lsp_info(&status);
        assert!(text.contains("rust_analyzer  /proj  (2 open buffers)"));
        assert!(text.contains("Starting:\n  - gopls  /go\n"));
        assert!(text.contains("lua_ls  /lua  error: binary not found"));
        assert!(text.contains("taplo  /other  (run :Trust /other)"));
        assert!(text.contains("rust_analyzer  /plugin-data/worktree  (plugin data directory)"));
        assert!(text.contains("rust_analyzer  (rust)"));
    }

    #[test]
    fn plugins_info_formats_states_crash_counts_and_last_errors() {
        let now = Instant::now();
        let mut map = BTreeMap::new();
        map.insert(
            "demo".to_owned(),
            PluginStatus {
                state: PluginState::Quarantined,
                crashes: 4,
                last_error: Some("stopped unexpectedly".to_owned()),
                subscribed: BTreeSet::new(),
            },
        );
        map.insert(
            "backoff-plug".to_owned(),
            PluginStatus {
                state: PluginState::Backoff {
                    retry_at: now + Duration::from_secs(3),
                },
                crashes: 1,
                last_error: Some("exit 1".to_owned()),
                subscribed: BTreeSet::new(),
            },
        );
        let text = format_plugins_info(&map, now);
        assert!(text.contains("demo: quarantined (run :PluginRestart demo)  crashes=4"));
        assert!(text.contains("last error: stopped unexpectedly"));
        assert!(text.contains("backoff-plug: backoff (retry in 4s)  crashes=1"));
        assert!(text.contains("last error: exit 1"));
    }

    #[test]
    fn open_view_reuses_split_window_for_lspinfo_and_plugins() {
        let mut editor = EditorState::new();
        editor.open_text("code\n", None);
        let grid = CellGrid::new(80, 24);

        open_view(
            "Language servers",
            "first\n",
            LSP_INFO_FILETYPE,
            &mut editor,
            &grid,
        );
        let after_first = editor.tabs()[&editor.active_tab_id()].len();
        assert_eq!(editor.active_buffer().filetype(), Some(LSP_INFO_FILETYPE));
        assert_eq!(
            editor.unsaved_name(editor.active_buffer_id()),
            Some("Language servers"),
            "the tab would say [No Name]"
        );
        assert!(editor.active_buffer().readonly());

        open_view(
            "Language servers",
            "second\n",
            LSP_INFO_FILETYPE,
            &mut editor,
            &grid,
        );
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), after_first);
        assert_eq!(editor.active_buffer().rope().to_string(), "second\n");

        open_view("Plugins", "plugins\n", PLUGINS_FILETYPE, &mut editor, &grid);
        let after_plugins = editor.tabs()[&editor.active_tab_id()].len();
        assert_eq!(editor.active_buffer().filetype(), Some(PLUGINS_FILETYPE));
        assert!(editor.active_buffer().readonly());

        open_view(
            "Plugins",
            "plugins-2\n",
            PLUGINS_FILETYPE,
            &mut editor,
            &grid,
        );
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), after_plugins);
    }

    fn test_services() -> RuntimeServices {
        let (event_tx, _event_rx) = mpsc::sync_channel(8);
        let project_root = PathBuf::from(".");
        let modal = ModalEngine::new();
        RuntimeServices {
            xdg_paths: None,
            persistence: None,
            recovery: app::recovery::Recovery::new(None, event_tx.clone()),
            persistent_state: PersistentState::default(),
            history: app::history::History::start(
                &crate::config::history::HistoryConfig::default(),
                None,
                None,
            ),
            watcher: None,
            git_signs: app::buffers::git_signs_worker(event_tx.clone()),
            plugins: PluginHost::new(),
            externals: None,
            plugin_events: Vec::new(),
            key_hints: None,
            theme: builtin_theme_or_default("default", false),
            known_buffers: BTreeMap::new(),
            ec_applied: BTreeSet::new(),
            last_used: app::recent::LastUsed::default(),
            lsp: None,
            progress: lsp::progress::ProgressOverlay::new(Duration::from_secs(1), Instant::now()),
            tree_float: None,
            dialog: app::dialog::DialogState::new(),
            questions: app::questions::Questions::new(Duration::ZERO, Instant::now()),
            late_plugins: app::late_plugins::PluginLoader::new(project_root, &event_tx),
            config_reload: app::reload::ConfigReload::new(modal.registry().clone()),
            event_tx,
        }
    }

    #[test]
    fn lifecycle_commands_refresh_open_status_splits_without_changing_focus() {
        let mut editor = EditorState::new();
        let code_buf = editor.open_text("fn main() {}\n", None);
        let code_win = editor.active_window_id();
        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(80, 24);
        let mut services = test_services();

        open_view(
            "Language servers",
            "stale lsp info\n",
            LSP_INFO_FILETYPE,
            &mut editor,
            &grid,
        );
        let lsp_buf = editor.active_buffer_id();

        open_view(
            "Plugins",
            "stale plugins info\n",
            PLUGINS_FILETYPE,
            &mut editor,
            &grid,
        );
        let plugins_buf = editor.active_buffer_id();

        assert!(editor.focus_window(code_win));
        let windows_before = editor.tabs()[&editor.active_tab_id()].len();

        run_command(
            LSP_TRUST_COMMAND,
            &mut editor,
            &mut modal,
            &grid,
            &mut services,
        );
        assert_eq!(editor.active_window_id(), code_win);
        assert_eq!(editor.active_buffer_id(), code_buf);
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), windows_before);
        assert!(
            editor
                .buffer(lsp_buf)
                .unwrap()
                .rope()
                .to_string()
                .contains(LSP_DISABLED_MESSAGE)
        );

        editor.replace_buffer_text(lsp_buf, "stale again\n");
        run_command(
            LSP_RESTART_COMMAND,
            &mut editor,
            &mut modal,
            &grid,
            &mut services,
        );
        assert_eq!(editor.active_window_id(), code_win);
        assert!(
            editor
                .buffer(lsp_buf)
                .unwrap()
                .rope()
                .to_string()
                .contains(LSP_DISABLED_MESSAGE)
        );

        run_command(
            PLUGIN_RESTART_COMMAND,
            &mut editor,
            &mut modal,
            &grid,
            &mut services,
        );
        assert_eq!(editor.active_window_id(), code_win);
        assert_eq!(editor.active_buffer_id(), code_buf);
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), windows_before);
        assert!(
            editor
                .buffer(plugins_buf)
                .unwrap()
                .rope()
                .to_string()
                .contains("No external plugins configured.")
        );
    }
}
