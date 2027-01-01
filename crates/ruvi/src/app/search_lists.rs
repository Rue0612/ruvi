//! The picker's lists that need the editor or the modal engine: the word under
//! the cursor (`<leader>sw`), the text of the open files (`<leader>s/`), the
//! buffer's lines (`<leader>/`), the problems of the open files
//! (`<leader>sd`), help (`<leader>sh`), keys (`<leader>sk`), commands
//! (`<leader>sc`) and the searches themselves (`<leader>ss`), and what
//! choosing from them does. Also the files of Ruvi's config folder (`<leader>sn`), as the host knows where it is.

use std::path::Path;

use ruvi_core::coords::BufferPoint;
use ruvi_modal::keymap_spec::name_of_action;
use ruvi_modal::{CommandId, KeyScope, KeymapRegistry, word_under_cursor};

use ruvi_protocols::lsp::navigate::NavKind;

use crate::app::read_only_view::open_help_topic;
use crate::cmdline_completion::listed_commands;
use crate::external_plugins::PENDING;
use crate::features::picker::{
    self, FILES_COMMAND, GREP_COMMAND, LINES_COMMAND, ListItem, OPEN_GREP_COMMAND,
    PROBLEMS_COMMAND, PROJECT_SYMBOLS_COMMAND, Picker, RECENT_COMMAND, SYMBOLS_COMMAND,
    TABS_COMMAND, THEMES_COMMAND,
};
use crate::*;

const WORD: &str = "picker.word";
const SEARCHES: &str = "picker.searches";
const RESUME: &str = "picker.resume";
const HELP: &str = "picker.help";
const KEYMAPS: &str = "picker.keymaps";
const COMMANDS: &str = "picker.commands";
const CONFIG: &str = "picker.config";

/// The searches `<leader>ss` lists, by command.
const LISTED: [(&str, &str); 16] = [
    (FILES_COMMAND, "Files of the project"),
    (GREP_COMMAND, "Text in the project"),
    (OPEN_GREP_COMMAND, "Text in the open files"),
    (WORD, "Word under the cursor"),
    (LINES_COMMAND, "Lines of this file"),
    (SYMBOLS_COMMAND, "Symbols of this file"),
    (PROJECT_SYMBOLS_COMMAND, "Symbols of the project"),
    (PROBLEMS_COMMAND, "Problems of the open files"),
    (TABS_COMMAND, "Open tabs"),
    (RECENT_COMMAND, "Recent files"),
    (HELP, "Help"),
    (KEYMAPS, "Keys"),
    (COMMANDS, "Commands"),
    (THEMES_COMMAND, "Themes"),
    (CONFIG, "Ruvi's config files"),
    (PENDING, "What waits for you in the chats"),
];

/// Said when the system names no folder for the config.
const NO_CONFIG_DIR: &str = "No config folder on this system";
/// Said when nothing was searched since Ruvi started.
const NO_SEARCH: &str = "No search to open again";
/// Said when there is no word to search for.
const NO_WORD: &str = "No word under the cursor";

/// Whether `id` is a list this module opens.
pub(crate) fn is_command(id: &str) -> bool {
    [
        WORD,
        OPEN_GREP_COMMAND,
        LINES_COMMAND,
        PROBLEMS_COMMAND,
        SYMBOLS_COMMAND,
        PROJECT_SYMBOLS_COMMAND,
        SEARCHES,
        RESUME,
        HELP,
        KEYMAPS,
        COMMANDS,
        THEMES_COMMAND,
        CONFIG,
    ]
    .contains(&id)
}

/// Opens the list `id` names.
pub(crate) fn open(
    id: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) {
    if id == SYMBOLS_COMMAND {
        ask_symbols(editor, modal, services);
        return;
    }
    if id == RESUME {
        resume(editor, modal, config, grid, services);
        return;
    }
    let tab_root = services
        .externals
        .as_ref()
        .and_then(|ext| ext.active_tab_root(editor))
        .map(Path::to_path_buf);
    if id == CONFIG {
        let Some(paths) = services.xdg_paths.clone() else {
            modal.set_status_message(Some(NO_CONFIG_DIR.to_owned()));
            return;
        };
        // With no file yet there is nothing to list: start one.
        let file = paths.config_file();
        if !file.exists() {
            let open = vec![HostRequest::OpenFile(file)];
            super::actions::apply_host_requests(open, editor, modal, config, grid, services);
            return;
        }
        services.plugins.load(picker::PLUGIN_NAME);
        if let Some(picker) = services.plugins.get_mut::<Picker>() {
            picker.open_in(CONFIG, paths.config_dir);
        }
        return;
    }
    if id == THEMES_COMMAND {
        let entries = crate::theme::discover_themes(
            services
                .xdg_paths
                .as_ref()
                .map(XdgPaths::themes_dir)
                .as_deref(),
        );
        let active = services.colorscheme.active.clone();
        services.colorscheme.begin_preview(&services.theme);
        services.plugins.load(picker::PLUGIN_NAME);
        if let Some(picker) = services.plugins.get_mut::<Picker>() {
            picker.open_themes(entries, &active);
        }
        return;
    }
    if id == PROJECT_SYMBOLS_COMMAND {
        let problem = match services.lsp.as_mut() {
            Some(lsp) => lsp.cannot_find_symbols(editor),
            None => Some(lsp::nav::TURNED_OFF),
        };
        if let Some(problem) = problem {
            modal.set_status_message(Some(problem.to_owned()));
            return;
        }
    }
    services.plugins.load(picker::PLUGIN_NAME);
    let Some(picker) = services.plugins.get_mut::<Picker>() else {
        return;
    };
    picker.follow_tab_root(tab_root.as_deref());
    match id {
        WORD => match word_under_cursor(editor.active_buffer(), editor.cursor()) {
            Some(word) => picker.open_word(word),
            None => modal.set_status_message(Some(NO_WORD.to_owned())),
        },
        OPEN_GREP_COMMAND => picker.open_grep_open(editor),
        LINES_COMMAND => picker.open_lines(editor),
        PROJECT_SYMBOLS_COMMAND => picker.open_project_symbols(),
        PROBLEMS_COMMAND => picker.open_problems(editor),
        SEARCHES => picker.open_list(SEARCHES, "Searches", search_items(modal.registry())),
        HELP => picker.open_list(HELP, "Help", help_items()),
        KEYMAPS => picker.open_list(KEYMAPS, "Keymaps", key_items(modal.registry())),
        COMMANDS => {
            let items = command_items(modal);
            picker.open_list(COMMANDS, "Commands", items);
        }
        _ => {}
    }
}

/// Asks the language server what the file defines. [`show_symbols`] opens the
/// list when the answer comes.
fn ask_symbols(editor: &mut EditorState, modal: &mut ModalEngine, services: &mut RuntimeServices) {
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        picker.start_afresh();
    }
    let message = match services.lsp.as_mut() {
        Some(lsp) => lsp.request(editor, NavKind::Symbols),
        None => Some(lsp::nav::TURNED_OFF.to_owned()),
    };
    if let Some(message) = message {
        modal.set_status_message(Some(message));
    }
}

/// Opens the list of symbols that a server just gave, unless the user went on
/// to something else meanwhile. Returns whether the screen changed.
pub(crate) fn show_symbols(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let lsp = services.lsp.as_mut();
    let Some(symbols) = lsp.and_then(lsp::sync::LspSync::take_symbols) else {
        return false;
    };
    let busy = modal.mode() != Mode::Normal
        || modal.waits_for_key()
        || editor.dialog().is_some()
        || services.plugins.focused().is_some();
    if busy || !services.plugins.load(picker::PLUGIN_NAME) {
        return false;
    }
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        picker.open_symbols(editor, symbols);
    }
    true
}

/// Brings the text typed in the list of the project's symbols to the language
/// server, and the answer back. Returns whether the screen changed.
pub(crate) fn find_symbols(
    editor: &EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let (Some(lsp), Some(picker)) = (services.lsp.as_mut(), services.plugins.get_mut::<Picker>())
    else {
        return false;
    };
    let reply = lsp.take_found_symbols();
    let changed = reply.is_some();
    if let Some(failure) = reply.and_then(|reply| picker.answer_symbols(reply)) {
        modal.set_status_message(Some(failure));
    }
    if let Some(query) = picker.next_symbol_search() {
        lsp.find_symbols(editor, query);
    }
    changed
}

/// Opens the last search again, with its text and its row.
fn resume(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) {
    let picker = services.plugins.get_mut::<Picker>();
    let Some(last) = picker.and_then(|picker| picker.last_search()) else {
        modal.set_status_message(Some(NO_SEARCH.to_owned()));
        return;
    };
    if let Some(word) = last.word.clone() {
        if let Some(picker) = services.plugins.get_mut::<Picker>() {
            picker.open_word(word);
        }
    } else {
        let command = Action::Custom(CommandId::new(last.command));
        // Only a list of the picker is asked for, and none quits.
        if let Err(err) = super::actions::execute_single_action(
            command, editor, modal, config, grid, None, services,
        ) {
            modal.show_error(err.to_string());
            return;
        }
    }
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        picker.restore(&last);
    }
}

/// Every search but the last one again, each with the key that opens it now.
fn search_items(registry: &KeymapRegistry) -> Vec<ListItem> {
    let entries = registry.all_entries();
    LISTED
        .iter()
        .map(|&(command, name)| {
            let action = Action::Custom(CommandId::new(command));
            let normal = KeyScope::Global(Mode::Normal);
            let key = entries
                .iter()
                .find(|(scope, entry)| *scope == normal && entry.action == action);
            ListItem {
                name: name.to_owned(),
                about: key.map_or_else(String::new, |(_, entry)| entry.sequence.to_notation()),
                request: HostRequest::Run(action),
            }
        })
        .collect()
}

fn help_items() -> Vec<ListItem> {
    help::all_tags()
        .into_iter()
        .map(|(tag, topic)| ListItem {
            request: HostRequest::Help(tag.clone()),
            name: tag,
            about: topic.to_owned(),
        })
        .collect()
}

fn command_items(modal: &ModalEngine) -> Vec<ListItem> {
    listed_commands(modal.user_commands())
        .into_iter()
        .map(|(line, about)| ListItem {
            name: format!(":{}", line.trim_end()),
            about,
            request: HostRequest::CommandLine(line),
        })
        .collect()
}

/// What choosing a key does: a command runs; anything else is only named, since
/// it may move, edit or quit, and is meant to be typed.
fn key_request(mode: Mode, keys: &str, action: Action) -> HostRequest {
    match action {
        Action::Custom(_) if mode == Mode::Normal => HostRequest::Run(action),
        _ => HostRequest::Message(format!("Press {keys} to run it")),
    }
}

/// The keys of the modes, sorted by mode and key. Keys that only work inside a
/// window of their own are left out.
fn key_items(registry: &KeymapRegistry) -> Vec<ListItem> {
    let mut rows: Vec<(&'static str, String, String, HostRequest)> = Vec::new();
    for (scope, entry) in registry.all_entries() {
        let (KeyScope::Global(mode) | KeyScope::ModeFiletype { mode, .. }) = scope else {
            continue;
        };
        let label = match mode {
            Mode::Normal => "n",
            Mode::Insert => "i",
            Mode::Command => "c",
            Mode::Visual(_) => "v",
            Mode::OperatorPending => "o",
            Mode::Select => "s",
        };
        let keys = entry.sequence.to_notation();
        let about = if entry.description.is_empty() {
            name_of_action(&entry.action).unwrap_or_default()
        } else {
            entry.description.clone()
        };
        // The three kinds of Visual mode share their keys.
        if !rows.iter().any(|r| r.0 == label && r.1 == keys) {
            let request = key_request(mode, &keys, entry.action);
            rows.push((label, keys, about, request));
        }
    }
    rows.sort_by(|a, b| (a.0 != "n", a.0, &a.1).cmp(&(b.0 != "n", b.0, &b.1)));
    rows.into_iter()
        .map(|(label, keys, about, request)| ListItem {
            name: format!("{label}  {keys}"),
            about,
            request,
        })
        .collect()
}

/// Does what was chosen from one of these lists.
pub(crate) fn accept(
    chosen: HostRequest,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) {
    match chosen {
        HostRequest::GoToLine { buffer, row, col } if editor.active_buffer_id() == buffer => {
            let to = BufferPoint::new(BufferRow(row), col);
            let pos = editor.active_buffer().point_to_char(to);
            editor.record_jump();
            editor.set_cursor(pos);
            sync_viewport(editor, grid.width(), grid.height());
        }
        HostRequest::Help(tag) => {
            open_help_topic(Some(&tag), editor, modal, services.tree_float);
        }
        HostRequest::CommandLine(line) => {
            if services.plugins.release_keys() {
                modal.open_command_line(&line, editor);
            }
        }
        HostRequest::Run(action) => {
            // Only commands come here, and no command quits.
            if let Err(err) = super::actions::execute_single_action(
                action, editor, modal, config, grid, None, services,
            ) {
                modal.show_error(err.to_string());
            }
        }
        HostRequest::PreviewTheme(name) => {
            super::colorscheme::preview_theme(&name, modal, config, services);
        }
        HostRequest::ApplyTheme { name, save } => {
            super::colorscheme::apply_theme(&name, save, modal, config, services);
        }
        HostRequest::RestoreTheme => {
            super::colorscheme::restore_theme(services);
        }
        _ => {}
    }
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
}

#[cfg(test)]
#[path = "search_lists_tests.rs"]
mod tests;
