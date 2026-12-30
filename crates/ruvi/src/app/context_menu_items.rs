//! Menu item builders and semantic action types for [`super::EditorMenu`].

use ruvi_core::editor::TabId;
use ruvi_core::overlays::{MenuGroup, MenuItem};
use ruvi_core::registers::RegisterName;
use ruvi_modal::{CommandId, KeyScope, KeymapRegistry, OperatorKind, OperatorTarget};

use crate::external_plugins::{MenuRun, Offer};
use crate::features::picker::choose::{FLOAT as TAB_LIST_FLOAT, KEYS as KEYS_TAB_LIST};
use crate::keymaps::{LSP as LSP_KEYS, key_hint_for_command, key_hint_for_grammar_action};
use crate::*;

/// Semantic action executed when an [`super::EditorMenu`] item is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EditorMenuAction {
    /// Dispatch a semantic modal [`Action`] through [`execute_actions`].
    Modal(Action),
    /// Insert the unnamed register text at the cursor in Insert mode.
    InsertPaste,
    /// Switch to a tab from the tabline menu.
    GoToTab(TabId),
    /// Close a tab from the tabline menu.
    CloseTab { tab: TabId, save: bool },
    /// Run an external plugin's chat/map/card menu action.
    Plugin { tab: TabId, run: MenuRun },
}

pub(super) type BuiltMenu = (Vec<MenuGroup>, Vec<EditorMenuAction>);

fn mode_scopes(editor: &EditorState, mode: Mode) -> Vec<KeyScope> {
    let mut scopes = Vec::with_capacity(2);
    let buf = editor.active_buffer();
    let ft = buf.filetype().map(str::to_owned).or_else(|| {
        buf.path()
            .and_then(|path| ruvi_core::statusline::guess_filetype(path))
    });
    if let Some(filetype) = ft {
        scopes.push(KeyScope::ModeFiletype {
            mode,
            filetype: filetype.into(),
        });
    }
    scopes.push(KeyScope::Global(mode));
    scopes
}

pub(super) fn build_tab_menu(tab: TabId, registry: &KeymapRegistry) -> BuiltMenu {
    let scopes = [KeyScope::Popup(TAB_LIST_FLOAT)];
    let hint = |preferred, cmd| {
        key_hint_for_command(registry, &scopes, KEYS_TAB_LIST, Some(preferred), cmd)
    };
    let groups = vec![
        MenuGroup::new(
            None,
            vec![MenuItem::new("Go to tab", hint("<CR>", "tab_list.go"))],
        ),
        MenuGroup::new(
            None,
            vec![
                MenuItem::new("Save and close", hint("x", "tab_list.save_close")),
                MenuItem::new("Close", hint("d", "tab_list.close")),
            ],
        ),
    ];
    let actions = vec![
        EditorMenuAction::GoToTab(tab),
        EditorMenuAction::CloseTab { tab, save: true },
        EditorMenuAction::CloseTab { tab, save: false },
    ];
    (groups, actions)
}

pub(super) fn build_offer_menu(offer: Offer) -> BuiltMenu {
    let mut actions = Vec::new();
    let groups = offer
        .groups
        .into_iter()
        .map(|(name, offered)| {
            let items = offered
                .into_iter()
                .map(|offered| {
                    actions.push(EditorMenuAction::Plugin {
                        tab: offer.tab,
                        run: offered.run,
                    });
                    MenuItem::new(offered.label, offered.key)
                })
                .collect();
            MenuGroup::new(name.as_deref(), items)
        })
        .collect();
    (groups, actions)
}

pub(super) fn build_debug_menu(offered: Vec<debugger::Offered>) -> BuiltMenu {
    let mut actions = Vec::with_capacity(offered.len());
    let items = offered
        .into_iter()
        .map(|offered| {
            actions.push(EditorMenuAction::Modal(Action::Custom(CommandId::new(
                offered.command,
            ))));
            MenuItem::new(offered.label, offered.key)
        })
        .collect();
    (vec![MenuGroup::new(None, items)], actions)
}

pub(super) fn build_insert_menu() -> BuiltMenu {
    let groups = vec![MenuGroup::new(
        None,
        vec![
            MenuItem::new("Paste", ""),
            MenuItem::new("Normal mode", "<Esc>"),
        ],
    )];
    let actions = vec![
        EditorMenuAction::InsertPaste,
        EditorMenuAction::Modal(Action::ExitInsert),
    ];
    (groups, actions)
}

pub(super) fn build_text_menu(
    editor: &EditorState,
    registry: &KeymapRegistry,
    mode: Mode,
    code: bool,
) -> BuiltMenu {
    let scopes = mode_scopes(editor, mode);
    let paste_action = Action::Paste {
        register: None,
        after: true,
        count: 1,
    };
    let mut groups = Vec::new();
    let mut actions = Vec::new();
    if mode.is_visual() {
        let yank = Action::ApplyOperator {
            op: OperatorKind::Yank,
            register: None,
            count: 1,
            target: OperatorTarget::VisualSelection,
        };
        let cut = Action::ApplyOperator {
            op: OperatorKind::Delete,
            register: None,
            count: 1,
            target: OperatorTarget::VisualSelection,
        };
        groups.push(MenuGroup::new(
            None,
            vec![
                MenuItem::new(
                    "Copy",
                    key_hint_for_grammar_action(registry, &scopes, &yank, "y"),
                ),
                MenuItem::new(
                    "Cut",
                    key_hint_for_grammar_action(registry, &scopes, &cut, "d"),
                ),
                MenuItem::new(
                    "Paste",
                    key_hint_for_grammar_action(registry, &scopes, &paste_action, "p"),
                ),
            ],
        ));
        actions.push(EditorMenuAction::Modal(yank));
        actions.push(EditorMenuAction::Modal(cut));
        actions.push(EditorMenuAction::Modal(paste_action));
        return (groups, actions);
    }
    groups.push(MenuGroup::new(
        None,
        vec![MenuItem::new(
            "Paste",
            key_hint_for_grammar_action(registry, &scopes, &paste_action, "p"),
        )],
    ));
    actions.push(EditorMenuAction::Modal(paste_action));
    if code {
        let lsp_items = [
            ("Go to definition", "lsp.definition", "gd"),
            ("References", "lsp.references", "grr"),
            ("Rename", "lsp.rename", "grn"),
            ("Code actions", "lsp.code_action", "gra"),
            ("Documentation", "lsp.hover", "K"),
        ];
        let mut items = Vec::with_capacity(lsp_items.len());
        for (label, cmd, preferred) in lsp_items {
            let key = key_hint_for_command(registry, &scopes, LSP_KEYS, Some(preferred), cmd);
            items.push(MenuItem::new(label, key));
            actions.push(EditorMenuAction::Modal(Action::Custom(CommandId::new(cmd))));
        }
        groups.push(MenuGroup::new(Some("LSP"), items));
    }
    (groups, actions)
}

pub(super) fn cursor_anchor(editor: &EditorState, grid: &CellGrid) -> (u16, u16) {
    let (cols, rows) = (grid.width(), grid.height());
    let (rects, _, _) = editor.compute_tab_layout(cols, rows);
    let active_id = editor.active_window_id();
    if let Some(wr) = rects.iter().find(|wr| wr.window_id == active_id) {
        let win = editor.active_window();
        let buf = editor.active_buffer();
        let c = win.cursor.0.min(buf.rope().len_chars());
        let line = buf.rope().char_to_line(c);
        let col_offset = c.saturating_sub(buf.rope().line_to_char(line));
        let rel_row = line.saturating_sub(win.top_visual_row.0);
        let max_row = wr.rect.row.saturating_add(wr.rect.height.saturating_sub(1));
        let max_col = wr.rect.col.saturating_add(wr.rect.width.saturating_sub(1));
        let row = wr
            .rect
            .row
            .saturating_add(u16::try_from(rel_row).unwrap_or(0))
            .min(max_row);
        let col = wr
            .rect
            .col
            .saturating_add(u16::try_from(col_offset).unwrap_or(0))
            .min(max_col);
        return (row, col);
    }
    grid.cursor_pos().unwrap_or((0, 0))
}

pub(super) fn move_cursor_to_click(
    editor: &mut EditorState,
    wr: ruvi_core::layout::WindowRect,
    col: u16,
    row: u16,
    mode: Mode,
) {
    let fillers = editor.window_diff_filler_before(wr.window_id);
    let at = editor.window(wr.window_id).and_then(|win| {
        let buf = editor.buffer(win.buffer_id)?;
        window_click_to_char_idx(col, row, wr.rect, win, buf, mode, fillers.as_deref())
    });
    if let Some(at) = at {
        editor.set_cursor(at);
    }
}

pub(super) fn dispatch_action(
    action: EditorMenuAction,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    match action {
        EditorMenuAction::Plugin { tab, run } => {
            if let Some(externals) = services.externals.as_mut() {
                let ui = externals.plugin_ui_mut();
                if let Some(message) = ui.run_right_click(&run, tab, editor) {
                    modal.set_status_message(Some(message));
                }
                super::super::pending::open_if_asked(editor, services);
            }
            Ok(None)
        }
        EditorMenuAction::Modal(modal_action) => execute_actions(
            vec![modal_action],
            editor,
            modal,
            config,
            grid,
            frontend,
            services,
        ),
        EditorMenuAction::InsertPaste => {
            let entry = editor.read_register_with(RegisterName::Unnamed, None, None, None);
            if let Some(entry) = entry
                && !entry.text.is_empty()
            {
                return execute_actions(
                    vec![Action::InsertPaste(entry.text)],
                    editor,
                    modal,
                    config,
                    grid,
                    frontend,
                    services,
                );
            }
            modal.set_status_message(Some("Register is empty".to_owned()));
            Ok(None)
        }
        EditorMenuAction::GoToTab(_) | EditorMenuAction::CloseTab { .. } => Ok(None),
    }
}
