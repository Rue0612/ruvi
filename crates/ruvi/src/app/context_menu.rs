//! The context menu of the editor, a tab, a chat or a map (the file tree and
//! the list of open tabs hold their own).

use std::cell::Cell;

use ruvi_core::overlays::{ContextMenu, MenuGroup, MenuInput, MenuOutcome};
use ruvi_modal::KeySequence;
use ruvi_tui::ui::{context_menu_area, context_menu_item_at, draw_context_menu};

use crate::app::mouse::breakpoint_row_at;
use crate::external_plugins::Offer;
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};
use crate::*;

#[path = "context_menu_items.rs"]
mod items;

use self::items::{
    EditorMenuAction, build_debug_menu, build_insert_menu, build_offer_menu, build_tab_menu,
    build_text_menu, cursor_anchor, dispatch_action, move_cursor_to_click,
};

const PLUGIN_NAME: &str = "editor_menu";
/// Bindable command and `:menu` target that opens the context menu at the cursor.
pub(crate) const OPEN_COMMAND: &str = "context_menu.open";
const TOO_SMALL_MSG: &str = "Terminal too small for context menu";
pub(crate) const CLOSED_ON_RESIZE_MSG: &str = "Context menu closed: terminal too small";

#[derive(Default)]
pub(crate) struct EditorMenu {
    menu: Option<ContextMenu>,
    /// Semantic action parallel to `menu.items`.
    actions: Vec<EditorMenuAction>,
    /// A right click still to be answered, at `(row, col)`.
    asked: Option<(u16, u16)>,
    /// Chosen action waiting for the event loop to execute.
    pending_action: Option<EditorMenuAction>,
    /// Status notice queued when a resize auto-closes an open context menu.
    notice: Option<&'static str>,
    /// Keys so far of an item whose key is longer than one.
    pending: String,
    /// The screen's size at the last draw or open, which places the menu.
    screen: Cell<Option<(u16, u16)>>,
    /// Set during render if the viewport shrank below the minimum menu size.
    dismissed: Cell<bool>,
}

impl EditorMenu {
    fn open(
        &mut self,
        groups: Vec<MenuGroup>,
        actions: Vec<EditorMenuAction>,
        at: (u16, u16),
        screen: (u16, u16),
    ) -> bool {
        self.screen.set(Some(screen));
        self.pending.clear();
        self.dismissed.set(false);
        let menu = ContextMenu::new(groups, at);
        if context_menu_area(&menu, screen.0, screen.1).is_none() {
            self.menu = None;
            self.actions.clear();
            return false;
        }
        self.actions = actions;
        self.menu = Some(menu);
        true
    }

    fn sync_viewport(&mut self, screen: (u16, u16)) -> bool {
        self.screen.set(Some(screen));
        if self.dismissed.get()
            || self
                .menu
                .as_ref()
                .is_some_and(|menu| context_menu_area(menu, screen.0, screen.1).is_none())
        {
            let closed = self.menu.take().is_some();
            self.actions.clear();
            self.pending.clear();
            self.dismissed.set(false);
            return closed;
        }
        false
    }

    /// Opens the menu of a chat or a map.
    fn offer(&mut self, offer: Offer, at: (u16, u16), screen: (u16, u16)) -> bool {
        let (groups, actions) = build_offer_menu(offer);
        self.open(groups, actions, at, screen)
    }

    /// Closes an open menu if it no longer fits `(cols, rows)`.
    /// Returns `true` when an open menu was closed.
    pub(crate) fn clamp_to_viewport(&mut self, cols: u16, rows: u16) -> bool {
        if self.sync_viewport((cols, rows)) {
            return true;
        }
        if let Some(menu) = self.menu.as_mut()
            && let Some(area) = context_menu_area(menu, cols, rows)
        {
            menu.sync_scroll(area.visible_items());
        }
        false
    }

    #[cfg(test)]
    pub(crate) const fn menu(&self) -> Option<&ContextMenu> {
        self.menu.as_ref()
    }

    /// Opens the menu of a line's signs and number.
    fn open_debug(
        &mut self,
        offered: Vec<debugger::Offered>,
        at: (u16, u16),
        screen: (u16, u16),
    ) -> bool {
        if offered.is_empty() {
            return false;
        }
        let (groups, actions) = build_debug_menu(offered);
        self.open(groups, actions, at, screen)
    }

    fn input(&mut self, input: &MenuInput, cx: &mut PluginContext<'_>) {
        let screen = if cx.term_size.0 > 0 && cx.term_size.1 > 0 {
            self.screen.set(Some(cx.term_size));
            cx.term_size
        } else {
            self.screen.get().unwrap_or(cx.term_size)
        };
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        match menu.input(input) {
            MenuOutcome::Open => {
                if let Some(area) = context_menu_area(menu, screen.0, screen.1) {
                    menu.sync_scroll(area.visible_items());
                }
            }
            MenuOutcome::Closed => {
                self.menu = None;
                self.actions.clear();
                self.pending.clear();
            }
            MenuOutcome::Chosen(index) => {
                self.menu = None;
                self.pending.clear();
                let chosen = self.actions.get(index).cloned();
                self.actions.clear();
                match chosen {
                    Some(EditorMenuAction::GoToTab(tab)) => cx.request(HostRequest::GoToTab(tab)),
                    Some(EditorMenuAction::CloseTab { tab, save }) => {
                        cx.request(HostRequest::CloseTab { tab, save });
                    }
                    Some(other) => self.pending_action = Some(other),
                    None => {}
                }
            }
        }
    }

    /// The input `key` stands for; `None` while it starts a longer key.
    fn read(&mut self, key: KeyPress) -> Option<MenuInput> {
        let key = key.normalized();
        let started = !self.pending.is_empty();
        self.pending.push_str(&KeySequence(vec![key]).to_notation());
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| menu.has_key_prefix(&self.pending))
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
        if self.sync_viewport(cx.term_size) {
            cx.request(HostRequest::Message(CLOSED_ON_RESIZE_MSG.to_owned()));
            return;
        }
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
                self.actions.clear();
                self.dismissed.set(false);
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

/// Closes any open context menu across editor, file tree, and tab list when
/// the terminal shrinks below its minimum usable size.
pub(crate) fn on_resize(services: &mut RuntimeServices, cols: u16, rows: u16) -> bool {
    let mut closed = false;
    if let Some(plugin) = services.plugins.get_mut::<EditorMenu>() {
        closed |= plugin.clamp_to_viewport(cols, rows);
    }
    if let Some(tree) = services.plugins.get_mut::<FileTree>() {
        closed |= tree.clamp_menu_to_viewport(cols, rows);
    }
    if let Some(picker) = services
        .plugins
        .get_mut::<crate::features::picker::Picker>()
    {
        closed |= picker.clamp_menu_to_viewport(cols, rows);
    }
    if closed && let Some(plugin) = services.plugins.get_mut::<EditorMenu>() {
        plugin.notice = Some(CLOSED_ON_RESIZE_MSG);
    }
    closed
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

/// Opens the editor context menu from a keyboard command (`context_menu.open`
/// or `:menu`), anchored at the active cursor.
pub(crate) fn open_keyboard(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) {
    let screen = (grid.width(), grid.height());
    let at = cursor_anchor(editor, grid);
    let code = services.lsp.is_some();
    let offer = services.externals.as_mut().and_then(|externals| {
        let ui = externals.plugin_ui_mut();
        ui.right_click_offer(editor, modal.registry(), at)
    });
    let Some(plugin) = services.plugins.get_mut::<EditorMenu>() else {
        return;
    };
    let opened = match offer {
        Some(offer) => plugin.offer(offer, at, screen),
        None => open_for_window(plugin, at, false, editor, modal, screen, code),
    };
    if !opened && modal.status_message().is_none() {
        modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
    }
}

/// Opens the menu a right click asked for and executes any chosen semantic
/// action. Returns the exit code when that action quits.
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
    let pending_action = plugin.pending_action.take();
    if let Some(notice) = plugin.notice.take() {
        modal.set_status_message(Some(notice.to_owned()));
    }
    if let Some(action) = pending_action {
        let done = dispatch_action(action, editor, modal, config, grid, frontend, services)?;
        if done.is_some() {
            return Ok(done);
        }
    }
    if let Some(at) = asked {
        let screen = (grid.width(), grid.height());
        let offer = services.externals.as_mut().and_then(|externals| {
            let ui = externals.plugin_ui_mut();
            ui.right_click_offer(editor, modal.registry(), at)
        });
        let debug = debugger::panel_menu(at, editor, &mut services.plugins);
        if let Some(plugin) = services.plugins.get_mut::<EditorMenu>() {
            match (debug, offer) {
                (Some(offered), _) => {
                    if !offered.is_empty() && !plugin.open_debug(offered, at, screen) {
                        modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
                    }
                }
                (None, Some(offer)) => {
                    if !plugin.offer(offer, at, screen) {
                        modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
                    }
                }
                (None, None) => open_at(plugin, at, editor, modal, screen, code),
            }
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
            let (groups, actions) = build_tab_menu(tab, modal.registry());
            if !plugin.open(groups, actions, (row, col), (cols, rows)) {
                modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
            }
        }
        return;
    }
    if !open_for_window(plugin, (row, col), true, editor, modal, (cols, rows), lsp)
        && modal.status_message().is_none()
    {
        // Only surface too-small notice when we actually attempted to open.
    }
}

fn open_for_window(
    plugin: &mut EditorMenu,
    (row, col): (u16, u16),
    from_pointer: bool,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    (cols, rows): (u16, u16),
    lsp: bool,
) -> bool {
    let (rects, _, _) = editor.compute_tab_layout(cols, rows);
    let wr = if from_pointer {
        rects
            .iter()
            .find(|wr| rect_contains(wr.rect, col, row))
            .copied()
    } else {
        rects
            .iter()
            .find(|wr| wr.window_id == editor.active_window_id())
            .copied()
    };
    let Some(wr) = wr else {
        return false;
    };
    let Some(buffer) = editor.window(wr.window_id).map(|win| win.buffer_id) else {
        return false;
    };
    // A plugin's view (chat, map, home) is a scratch buffer with its own keys.
    if editor.is_scratch(buffer) {
        return false;
    }
    if wr.window_id != editor.active_window_id() {
        modal.exit_visual_on_focus_change();
        editor.focus_window(wr.window_id);
        if viewports_need_sync(editor, cols, rows) {
            sync_viewport(editor, cols, rows);
        }
    }
    let mode = modal.mode();
    if mode == Mode::Insert {
        if from_pointer {
            move_cursor_to_click(editor, wr, col, row, Mode::Insert);
        }
        let (groups, actions) = build_insert_menu();
        if !plugin.open(groups, actions, (row, col), (cols, rows)) {
            modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
            return false;
        }
        return true;
    }
    let visual = mode.is_visual();
    if !visual && mode != Mode::Normal {
        modal.set_status_message(Some("Context menu unavailable in current mode".to_owned()));
        return false;
    }
    if from_pointer && let Some(line) = breakpoint_row_at(editor, wr.rect, col, row) {
        modal.exit_visual_on_focus_change();
        let start = editor.active_buffer().rope().line_to_char(line);
        editor.set_cursor(CharIdx(start));
        if !plugin.open_debug(
            debugger::line_menu(editor, modal.registry()),
            (row, col),
            (cols, rows),
        ) {
            modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
            return false;
        }
        return true;
    }
    if from_pointer && !visual {
        move_cursor_to_click(editor, wr, col, row, Mode::Normal);
    }
    let buf = editor.active_buffer();
    let code = lsp
        && buf.path().is_some_and(|path| {
            buf.filetype().is_some() || ruvi_core::statusline::guess_filetype(path).is_some()
        });
    let (groups, actions) = build_text_menu(editor, modal.registry(), mode, code && !visual);
    if !plugin.open(groups, actions, (row, col), (cols, rows)) {
        modal.set_status_message(Some(TOO_SMALL_MSG.to_owned()));
        return false;
    }
    true
}

#[cfg(test)]
#[path = "context_menu_tests.rs"]
mod tests;
