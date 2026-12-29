//! The menu of a right click on the editor, a tab, a chat or a map (the file
//! tree and the list of open tabs hold their own).

use std::cell::Cell;

use ruvi_core::editor::TabId;
use ruvi_core::overlays::{ContextMenu, MenuGroup, MenuInput, MenuItem, MenuOutcome};
use ruvi_modal::{CommandId, KeySequence};
use ruvi_tui::ui::{context_menu_area, context_menu_item_at, draw_context_menu};

use crate::app::mouse::breakpoint_row_at;
use crate::external_plugins::{MenuRun, Offer};
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};
use crate::*;

const PLUGIN_NAME: &str = "editor_menu";

/// Label and keys of an editor action: taking it types the keys.
type Typed = (&'static str, &'static str);

/// A group's name and actions.
type Group = (Option<&'static str>, &'static [Typed]);

const SELECTION: &[Group] = &[(None, &[("Copy", "y"), ("Cut", "d"), ("Paste", "p")])];
const TEXT: &[Group] = &[(None, &[("Paste", "p")])];
/// Added where a language server may answer.
const CODE: &[Group] = &[(
    Some("LSP"),
    &[
        ("Go to definition", "gd"),
        ("References", "grr"),
        ("Rename", "grn"),
        ("Code actions", "gra"),
        ("Documentation", "K"),
    ],
)];

/// A tab's actions.
const TAB: &[Group] = &[
    (None, &[("Go to tab", "<CR>")]),
    (None, &[("Save and close", "x"), ("Close", "d")]),
];

fn groups(of: &[Group]) -> Vec<MenuGroup> {
    of.iter()
        .map(|&(name, items)| {
            let items = items
                .iter()
                .map(|&(label, keys)| MenuItem::new(label, keys))
                .collect();
            MenuGroup::new(name, items)
        })
        .collect()
}

/// What the open menu acts on.
#[derive(Clone, Copy, Default)]
enum Target {
    #[default]
    Text,
    Tab(TabId),
    /// The line of a breakpoint, whose items run [`EditorMenu::commands`].
    Debug,
    /// The chat or map of a tab, whose items run [`EditorMenu::runs`].
    View(TabId),
}

#[derive(Default)]
pub(crate) struct EditorMenu {
    menu: Option<ContextMenu>,
    target: Target,
    /// A right click still to be answered, at `(row, col)`.
    asked: Option<(u16, u16)>,
    /// Keys of the chosen action, for the event loop to type.
    typed: Option<String>,
    /// What each item of a chat's or map's menu does.
    runs: Vec<MenuRun>,
    /// The command of each item of a line's menu.
    commands: Vec<&'static str>,
    /// The chosen one, for the event loop to run.
    chosen: Option<(TabId, MenuRun)>,
    /// Keys so far of an item whose key is longer than one.
    pending: String,
    /// The screen's size at the last draw or open, which places the menu.
    screen: Cell<Option<(u16, u16)>>,
    /// Set during render if the viewport shrank below the minimum menu size.
    dismissed: Cell<bool>,
}

impl EditorMenu {
    fn open(&mut self, target: Target, groups: Vec<MenuGroup>, at: (u16, u16)) {
        self.target = target;
        self.pending.clear();
        self.dismissed.set(false);
        let menu = ContextMenu::new(groups, at);
        let fits = self
            .screen
            .get()
            .is_none_or(|(cols, rows)| context_menu_area(&menu, cols, rows).is_some());
        self.menu = fits.then_some(menu);
    }

    fn sync_viewport(&mut self, screen: (u16, u16)) {
        self.screen.set(Some(screen));
        if self.dismissed.get()
            || self
                .menu
                .as_ref()
                .is_some_and(|menu| context_menu_area(menu, screen.0, screen.1).is_none())
        {
            self.menu = None;
            self.dismissed.set(false);
        }
    }

    /// Opens the menu of a chat or a map.
    fn offer(&mut self, offer: Offer, at: (u16, u16)) {
        self.runs.clear();
        let groups = offer.groups.into_iter().map(|(name, offered)| {
            let items = offered.into_iter().map(|offered| {
                self.runs.push(offered.run);
                MenuItem::new(offered.label, offered.key)
            });
            MenuGroup::new(name.as_deref(), items.collect())
        });
        let groups = groups.collect();
        self.open(Target::View(offer.tab), groups, at);
    }

    /// Opens the menu of a line's signs and number.
    fn open_debug(&mut self, offered: Vec<debugger::Offered>, at: (u16, u16)) {
        if offered.is_empty() {
            return;
        }
        self.commands = offered.iter().map(|offered| offered.command).collect();
        let items = offered.into_iter();
        let items = items.map(|offered| MenuItem::new(offered.label, offered.key));
        self.open(
            Target::Debug,
            vec![MenuGroup::new(None, items.collect())],
            at,
        );
    }

    fn input(&mut self, input: &MenuInput, cx: &mut PluginContext<'_>) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        match menu.input(input) {
            MenuOutcome::Open => {}
            MenuOutcome::Closed => self.menu = None,
            MenuOutcome::Chosen(index) => {
                let keys = menu.items.get(index).map(|item| item.key.clone());
                self.menu = None;
                let Some(keys) = keys else {
                    return;
                };
                match self.target {
                    Target::View(tab) => {
                        self.chosen = self.runs.get(index).map(|run| (tab, run.clone()));
                    }
                    Target::Debug => {
                        if let Some(&id) = self.commands.get(index) {
                            cx.request(HostRequest::Run(Action::Custom(CommandId::new(id))));
                        }
                    }
                    Target::Text => self.typed = Some(keys),
                    Target::Tab(tab) if keys == "<CR>" => cx.request(HostRequest::GoToTab(tab)),
                    Target::Tab(tab) => cx.request(HostRequest::CloseTab {
                        tab,
                        save: keys == "x",
                    }),
                }
            }
        }
    }

    /// The input `key` stands for; `None` while it starts a longer key.
    fn read(&mut self, key: KeyPress) -> Option<MenuInput> {
        let key = key.normalized();
        let started = !self.pending.is_empty();
        self.pending.push_str(&KeySequence(vec![key]).to_notation());
        let items = self.menu.as_ref().map_or(&[][..], |menu| &menu.items);
        if items
            .iter()
            .any(|item| item.key != self.pending && item.key.starts_with(&self.pending))
            && !items.iter().any(|item| item.key == self.pending)
        {
            return None;
        }
        let typed = std::mem::take(&mut self.pending);
        Some(match key.code {
            ModalKeyCode::Esc => MenuInput::Cancel,
            ModalKeyCode::Enter => MenuInput::Accept,
            ModalKeyCode::Down => MenuInput::Down,
            ModalKeyCode::Up => MenuInput::Up,
            ModalKeyCode::Char('j') if !started => MenuInput::Down,
            ModalKeyCode::Char('k') if !started => MenuInput::Up,
            _ => MenuInput::Key(typed),
        })
    }
}

impl Plugin for EditorMenu {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn has_focus(&self) -> bool {
        !self.dismissed.get()
            && self.menu.as_ref().is_some_and(|menu| {
                self.screen
                    .get()
                    .is_none_or(|(cols, rows)| context_menu_area(menu, cols, rows).is_some())
            })
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        self.sync_viewport(cx.term_size);
        if self.menu.is_none() {
            return;
        }
        if let Some(input) = self.read(key) {
            self.input(&input, cx);
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        self.sync_viewport(cx.term_size);
        let at = (mouse.row, mouse.column);
        match mouse.kind {
            MouseKind::Down(MouseButton::Left) => {
                if self.menu.is_none() {
                    return false;
                }
                let screen = self.screen.get().unwrap_or(cx.term_size);
                // A click beside the menu only leaves it.
                let input = self
                    .menu
                    .as_ref()
                    .and_then(|menu| context_menu_item_at(menu, screen, at))
                    .map_or(MenuInput::Cancel, MenuInput::Click);
                self.input(&input, cx);
                true
            }
            MouseKind::Down(MouseButton::Right) => {
                self.menu = None;
                self.asked = Some(at);
                true
            }
            _ => false,
        }
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let size = (grid.width(), grid.height());
        self.screen.set(Some(size));
        if self.dismissed.get() {
            return;
        }
        if let Some(menu) = &self.menu {
            if context_menu_area(menu, size.0, size.1).is_some() {
                draw_context_menu(grid, theme, menu);
            } else {
                self.dismissed.set(true);
            }
        }
    }
}

pub(crate) fn plugin_spec() -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Startup,
        events: &[],
        command_prefix: None,
        factory: Box::new(|| Box::<EditorMenu>::default()),
    }
}

/// Notes a right click on the editor's screen, for [`run`] to answer. A popup
/// with focus answers its own.
pub(crate) fn right_click(mouse: MouseEvent, services: &mut RuntimeServices) -> bool {
    if mouse.kind != MouseKind::Down(MouseButton::Right) || services.plugins.has_focus() {
        return false;
    }
    let Some(plugin) = services.plugins.get_mut::<EditorMenu>() else {
        return false;
    };
    plugin.asked = Some((mouse.row, mouse.column));
    true
}

/// Opens the menu a right click asked for and types the keys of a chosen
/// action. Returns the exit code when those keys quit.
pub(crate) fn run(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    let code = services.lsp.is_some();
    let Some(plugin) = services.plugins.get_mut::<EditorMenu>() else {
        return Ok(None);
    };
    let screen = (grid.width(), grid.height());
    plugin.sync_viewport(screen);
    let asked = plugin.asked.take();
    let chosen = plugin.chosen.take();
    if let Some((tab, run)) = chosen
        && let Some(externals) = services.externals.as_mut()
    {
        let ui = externals.plugin_ui_mut();
        if let Some(message) = ui.run_right_click(&run, tab, editor) {
            modal.set_status_message(Some(message));
        }
        super::pending::open_if_asked(editor, services);
    }
    if let Some(at) = asked {
        let screen = (grid.width(), grid.height());
        let offer = services.externals.as_mut().and_then(|externals| {
            let ui = externals.plugin_ui_mut();
            ui.right_click_offer(editor, modal.registry(), at)
        });
        let debug = debugger::panel_menu(at, editor, &mut services.plugins);
        if let Some(plugin) = services.plugins.get_mut::<EditorMenu>() {
            match offer {
                _ if debug.is_some() => plugin.open_debug(debug.unwrap_or_default(), at),
                Some(offer) => plugin.offer(offer, at),
                None => open_at(plugin, at, editor, modal, screen, code),
            }
        }
    }
    let Some(plugin) = services.plugins.get_mut::<EditorMenu>() else {
        return Ok(None);
    };
    let Some(typed) = plugin.typed.take() else {
        return Ok(None);
    };
    for key in typed.chars() {
        let key = KeyPress::new(ModalKeyCode::Char(key), ModalKeyModifiers::NONE);
        let context = build_scope_context(editor);
        let actions = modal.handle_key(key, &context);
        let done = execute_actions(actions, editor, modal, config, grid, frontend, services)?;
        if done.is_some() {
            return Ok(done);
        }
    }
    Ok(None)
}

/// Opens the menu of what is at `(row, col)`: a tab of the tabline, or the
/// text of a window, where the cursor moves first as with a left click.
fn open_at(
    plugin: &mut EditorMenu,
    (row, col): (u16, u16),
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    (cols, rows): (u16, u16),
    lsp: bool,
) {
    if editor.tabline_shown(rows) && row == 0 {
        let tabs = editor.tab_snapshots();
        if let Some(tab) = tabline_hit_test(&tabs, editor.tab_close(), cols, col, 0) {
            plugin.open(Target::Tab(tab), groups(TAB), (row, col));
        }
        return;
    }
    let (rects, _, _) = editor.compute_tab_layout(cols, rows);
    let Some(wr) = rects
        .iter()
        .find(|wr| rect_contains(wr.rect, col, row))
        .copied()
    else {
        return;
    };
    let Some(buffer) = editor.window(wr.window_id).map(|win| win.buffer_id) else {
        return;
    };
    // A plugin's view (chat, map, home) is a scratch buffer with its own keys.
    if editor.is_scratch(buffer) {
        return;
    }
    if wr.window_id != editor.active_window_id() {
        modal.exit_visual_on_focus_change();
        editor.focus_window(wr.window_id);
        if viewports_need_sync(editor, cols, rows) {
            sync_viewport(editor, cols, rows);
        }
    }
    let visual = modal.mode().is_visual();
    if !visual && modal.mode() != Mode::Normal {
        return;
    }
    if let Some(line) = breakpoint_row_at(editor, wr.rect, col, row) {
        modal.exit_visual_on_focus_change();
        let start = editor.active_buffer().rope().line_to_char(line);
        editor.set_cursor(CharIdx(start));
        plugin.open_debug(debugger::line_menu(editor, modal.registry()), (row, col));
        return;
    }
    if !visual {
        let fillers = editor.window_diff_filler_before(wr.window_id);
        let at = editor.window(wr.window_id).and_then(|win| {
            let buf = editor.buffer(win.buffer_id)?;
            window_click_to_char_idx(
                col,
                row,
                wr.rect,
                win,
                buf,
                Mode::Normal,
                fillers.as_deref(),
            )
        });
        if let Some(at) = at {
            editor.set_cursor(at);
        }
    }
    let buf = editor.active_buffer();
    let code = lsp
        && buf.path().is_some_and(|path| {
            buf.filetype().is_some() || ruvi_core::statusline::guess_filetype(path).is_some()
        });
    let mut all = groups(if visual { SELECTION } else { TEXT });
    if code && !visual {
        all.extend(groups(CODE));
    }
    plugin.open(Target::Text, all, (row, col));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> EditorMenu {
        let mut menu = EditorMenu::default();
        menu.open(Target::Text, groups(CODE), (0, 0));
        menu
    }

    fn typed(menu: &mut EditorMenu, key: char) -> Option<MenuInput> {
        menu.read(KeyPress::new(
            ModalKeyCode::Char(key),
            ModalKeyModifiers::NONE,
        ))
    }

    #[test]
    fn a_long_key_waits_for_its_end_before_it_takes_an_item() {
        let mut menu = menu();
        assert_eq!(typed(&mut menu, 'g'), None);
        assert_eq!(typed(&mut menu, 'r'), None);
        assert_eq!(
            typed(&mut menu, 'n'),
            Some(MenuInput::Key("grn".to_owned()))
        );
    }

    #[test]
    fn j_and_k_move_and_capital_k_is_an_item() {
        let mut menu = menu();
        assert_eq!(typed(&mut menu, 'j'), Some(MenuInput::Down));
        assert_eq!(typed(&mut menu, 'k'), Some(MenuInput::Up));
        assert_eq!(typed(&mut menu, 'K'), Some(MenuInput::Key("K".to_owned())));
    }

    #[test]
    fn degenerate_viewport_declines_and_clears_focus() {
        let mut menu = EditorMenu::default();
        let theme = UiTheme::default();

        // Refuses to open on a sub-minimum viewport.
        menu.sync_viewport((4, 10));
        menu.open(Target::Text, groups(CODE), (0, 0));
        assert!(!menu.has_focus());

        // Opens normally on a usable viewport, then clears focus when shrunk.
        menu.sync_viewport((80, 24));
        menu.open(Target::Text, groups(CODE), (0, 0));
        assert!(menu.has_focus());

        let mut tiny = CellGrid::new(5, 10);
        menu.render(&mut tiny, &theme);
        assert!(!menu.has_focus());

        // Stays dismissed even if the terminal later grows back.
        let mut normal = CellGrid::new(80, 24);
        menu.render(&mut normal, &theme);
        assert!(!menu.has_focus());
    }
}
