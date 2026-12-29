//! A list that opens ready to choose (the open tabs): its keys, set under
//! `[keymaps.tab_list]`, the search that `/` starts, and the menu of a right
//! click.

use std::cell::Cell;

use ruvi_core::editor::{FloatId, TabId};
use ruvi_core::overlays::{ContextMenu, MenuGroup, MenuInput, MenuItem, MenuOutcome};
use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{Action, KeyCode, KeyPress, KeyScope, KeySequence, KeymapRegistry};
use ruvi_tui::ui::{
    CellGrid, KeyHint, MouseButton, MouseEvent, MouseKind, UiTheme, context_menu_area,
    context_menu_item_at, draw_context_menu,
};

use super::Picker;
use super::source::PickerSource;
use crate::keymaps::key_hint_for_command;
use crate::plugin::{HostRequest, PluginContext};

const TOO_SMALL_MSG: &str = "Terminal too small for context menu";

/// Name of the keys' context in `[keymaps.tab_list]`.
pub(crate) const CONTEXT: &str = "tab_list";
/// The list's place in the keymap. The editor numbers its floats from the
/// bottom, so this one is never taken.
pub(crate) const FLOAT: FloatId = FloatId(u64::MAX);
pub(super) const SEARCH_KEYS: &[KeyHint] = &[
    ("Enter", "go"),
    ("Ctrl-n/p", "move"),
    ("Esc", "back to choosing"),
];

const GO: &str = "tab_list.go";
const CLOSE: &str = "tab_list.close";
const SAVE_CLOSE: &str = "tab_list.save_close";
const SEARCH: &str = "tab_list.search";
const DOWN: &str = "tab_list.down";
const UP: &str = "tab_list.up";
const LEAVE: &str = "tab_list.leave";
const MENU_CMD: &str = "tab_list.menu";

/// A group's name and actions: label, default key, command.
type Group = (
    Option<&'static str>,
    &'static [(&'static str, &'static str, &'static str)],
);

/// What the menu of a right click or keyboard menu trigger offers.
const MENU: [Group; 2] = [
    (None, &[("Go to tab", "<CR>", GO)]),
    (
        None,
        &[("Save and close", "x", SAVE_CLOSE), ("Close", "d", CLOSE)],
    ),
];

fn menu_groups(registry: &KeymapRegistry) -> Vec<MenuGroup> {
    let scopes = [KeyScope::Popup(FLOAT)];
    MENU.iter()
        .map(|&(name, items)| {
            let items = items
                .iter()
                .map(|&(label, fallback, command)| {
                    let key =
                        key_hint_for_command(registry, &scopes, KEYS, Some(fallback), command);
                    MenuItem::new(label, key)
                })
                .collect();
            MenuGroup::new(name, items)
        })
        .collect()
}

const fn row(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: CONTEXT,
        keys,
        action,
        desc,
    }
}

/// Default keys while the list waits for a choice.
pub(crate) const KEYS: &[DefaultBinding] = &[
    row("<CR>", GO, "Go to the tab"),
    row("d", CLOSE, "Close the tab"),
    row("<C-x>", CLOSE, "Close the tab"),
    row("x", SAVE_CLOSE, "Save and close the tab"),
    row("/", SEARCH, "Search the list"),
    row("m", MENU_CMD, "Open context menu"),
    row("j", DOWN, "Move down"),
    row("<Down>", DOWN, "Move down"),
    row("<C-n>", DOWN, "Move down"),
    row("k", UP, "Move up"),
    row("<Up>", UP, "Move up"),
    row("<C-p>", UP, "Move up"),
    row("q", LEAVE, "Close the list"),
    row("<Esc>", LEAVE, "Close the list"),
    row("<C-c>", LEAVE, "Close the list"),
];

/// What a list that opens ready to choose keeps.
#[derive(Default)]
pub(super) struct Choosing {
    /// `/` was pressed: keys are text.
    pub(super) searching: bool,
    pub(super) menu: Option<ContextMenu>,
    /// Multi-key prefix buffered while the context menu is open.
    menu_pending: String,
    /// The tab to be on again once a tab saved from the list has closed.
    pub(super) back: Option<TabId>,
    /// Where the rows were last drawn: `(top, left, cols, rows)`.
    pub(super) list: Cell<(u16, u16, usize, usize)>,
    /// The screen's size at the last draw, which places the menu.
    screen: Cell<(u16, u16)>,
}

impl Picker {
    pub(super) fn chooses(&self) -> bool {
        self.source
            .as_deref()
            .is_some_and(PickerSource::opens_choosing)
    }

    fn effective_screen(&self, term_size: (u16, u16)) -> (u16, u16) {
        if term_size.0 > 0 && term_size.1 > 0 {
            self.choosing.screen.set(term_size);
            term_size
        } else {
            self.choosing.screen.get()
        }
    }

    fn open_menu(&mut self, at: (u16, u16), cx: &mut PluginContext<'_>) {
        let screen = self.effective_screen(cx.term_size);
        self.choosing.menu_pending.clear();
        let menu = ContextMenu::new(menu_groups(cx.registry), at);
        if context_menu_area(&menu, screen.0, screen.1).is_none() {
            self.choosing.menu = None;
            cx.request(HostRequest::Message(TOO_SMALL_MSG.to_owned()));
            return;
        }
        self.choosing.searching = false;
        self.choosing.menu = Some(menu);
    }

    fn open_menu_at_selected(&mut self, cx: &mut PluginContext<'_>) {
        if self.selected_tab().is_none() {
            return;
        }
        let (top, left, _, rows) = self.choosing.list.get();
        let rel = self
            .selected
            .saturating_sub(self.scroll.get())
            .min(rows.saturating_sub(1));
        let row = top.saturating_add(u16::try_from(rel).unwrap_or(0));
        let col = left.saturating_add(2);
        self.open_menu((row, col), cx);
    }

    /// Closes an open tab-list context menu if it no longer fits `(cols, rows)`.
    /// Returns `true` when an open menu was closed.
    pub(crate) fn clamp_menu_to_viewport(&mut self, cols: u16, rows: u16) -> bool {
        self.choosing.screen.set((cols, rows));
        let Some(menu) = self.choosing.menu.as_mut() else {
            return false;
        };
        if let Some(area) = context_menu_area(menu, cols, rows) {
            menu.sync_scroll(area.visible_items());
            false
        } else {
            self.choosing.menu = None;
            self.choosing.menu_pending.clear();
            true
        }
    }

    fn dismiss_unrenderable_menu(&mut self, screen: (u16, u16)) {
        if self
            .choosing
            .menu
            .as_ref()
            .is_some_and(|menu| context_menu_area(menu, screen.0, screen.1).is_none())
        {
            self.choosing.menu = None;
            self.choosing.menu_pending.clear();
        }
    }

    /// Handles `key` for a list that opens ready to choose. `false` leaves it
    /// to the search.
    pub(super) fn choosing_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) -> bool {
        self.dismiss_unrenderable_menu(cx.term_size);
        let key = key.normalized();
        if self.choosing.searching {
            if key.code == KeyCode::Esc {
                self.choosing.searching = false;
                return true;
            }
            return false;
        }
        let screen = self.effective_screen(cx.term_size);
        if self.choosing.menu.is_some() {
            if self.clamp_menu_to_viewport(screen.0, screen.1) {
                cx.request(HostRequest::Message(
                    "Context menu closed: terminal too small".to_owned(),
                ));
                return true;
            }
            let started = !self.choosing.menu_pending.is_empty();
            self.choosing
                .menu_pending
                .push_str(&KeySequence(vec![key]).to_notation());
            if self
                .choosing
                .menu
                .as_ref()
                .is_some_and(|menu| menu.has_key_prefix(&self.choosing.menu_pending))
            {
                return true;
            }
            let typed = std::mem::take(&mut self.choosing.menu_pending);
            let command = if started {
                None
            } else {
                match cx.registry.resolve_exact(&[KeyScope::Popup(FLOAT)], &[key]) {
                    Some(Action::Custom(command)) => Some(command),
                    _ => None,
                }
            };
            let input = match command.as_ref().map(ruvi_modal::CommandId::as_str) {
                Some(DOWN) => MenuInput::Down,
                Some(UP) => MenuInput::Up,
                Some(LEAVE) => MenuInput::Cancel,
                Some(GO) => MenuInput::Accept,
                _ if key.code == KeyCode::Esc => MenuInput::Cancel,
                _ if key.code == KeyCode::Enter => MenuInput::Accept,
                _ if key.code == KeyCode::Down => MenuInput::Down,
                _ if key.code == KeyCode::Up => MenuInput::Up,
                _ => MenuInput::Key(typed),
            };
            self.menu_input(&input, cx);
            return true;
        }
        let action = cx.registry.resolve_exact(&[KeyScope::Popup(FLOAT)], &[key]);
        if let Some(Action::Custom(command)) = action {
            self.run_choice(command.as_str(), cx);
        }
        true
    }

    fn menu_input(&mut self, input: &MenuInput, cx: &mut PluginContext<'_>) {
        let screen = self.effective_screen(cx.term_size);
        let Some(menu) = self.choosing.menu.as_mut() else {
            return;
        };
        match menu.input(input) {
            MenuOutcome::Open => {
                if let Some(area) = context_menu_area(menu, screen.0, screen.1) {
                    menu.sync_scroll(area.visible_items());
                }
            }
            MenuOutcome::Closed => {
                self.choosing.menu = None;
                self.choosing.menu_pending.clear();
            }
            MenuOutcome::Chosen(index) => {
                self.choosing.menu_pending.clear();
                let mut all = MENU.iter().flat_map(|(_, items)| items.iter());
                if let Some((_, _, command)) = all.nth(index) {
                    self.run_choice(command, cx);
                }
            }
        }
    }

    fn selected_tab(&self) -> Option<TabId> {
        self.source.as_deref()?.tab(self.selected)
    }

    fn run_choice(&mut self, command: &str, cx: &mut PluginContext<'_>) {
        self.choosing.menu = None;
        self.choosing.menu_pending.clear();
        match command {
            GO => {
                let request = self.source.as_ref().and_then(|s| s.accept(self.selected));
                self.finish(request, cx);
            }
            CLOSE | SAVE_CLOSE => {
                if let Some(tab) = self.selected_tab() {
                    let save = command == SAVE_CLOSE;
                    cx.request(HostRequest::CloseTab { tab, save });
                }
            }
            SEARCH => self.choosing.searching = true,
            MENU_CMD => self.open_menu_at_selected(cx),
            DOWN => self.move_selection(1),
            UP => self.move_selection(-1),
            LEAVE => self.close(),
            _ => {}
        }
    }

    /// The row of the list under the mouse.
    fn row_at(&self, mouse: MouseEvent) -> Option<usize> {
        let (top, left, cols, rows) = self.choosing.list.get();
        let y = usize::from(mouse.row.checked_sub(top)?);
        let x = usize::from(mouse.column.checked_sub(left)?);
        let index = self.scroll.get() + y;
        (y < rows && x < cols && index < self.len()).then_some(index)
    }

    /// A click: the left one goes to a row or picks from the menu, the right
    /// one opens the menu of a row. `false` leaves the event to the wheel.
    pub(super) fn choosing_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        self.dismiss_unrenderable_menu(cx.term_size);
        let at = (mouse.row, mouse.column);
        match mouse.kind {
            MouseKind::Down(MouseButton::Left) => {
                if let Some(menu) = &self.choosing.menu {
                    let screen = self.effective_screen(cx.term_size);
                    // A click beside the menu only leaves it.
                    let input = context_menu_item_at(menu, screen, at)
                        .map_or(MenuInput::Cancel, MenuInput::Click);
                    self.menu_input(&input, cx);
                } else if let Some(index) = self.row_at(mouse) {
                    self.selected = index;
                    self.run_choice(GO, cx);
                }
                true
            }
            MouseKind::Down(MouseButton::Right) => {
                self.choosing.menu = None;
                self.choosing.menu_pending.clear();
                if let Some(index) = self.row_at(mouse) {
                    self.selected = index;
                    self.open_menu(at, cx);
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn draw_menu(&self, grid: &mut CellGrid, theme: &UiTheme) {
        self.choosing.screen.set((grid.width(), grid.height()));
        if let Some(menu) = &self.choosing.menu {
            draw_context_menu(grid, theme, menu);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ruvi_core::editor::{EditorState, OpenTab, TabId};
    use ruvi_modal::keymap_spec::{BindEnv, Binding, bind};
    use ruvi_modal::{KeyModifiers, KeymapRegistry};

    use super::*;
    use crate::features::picker::{Hooks, PLUGIN_NAME, plugin_spec};
    use crate::keymaps::{Features, register_feature_defaults};
    use crate::plugin::PluginHost;

    fn tab_picker_host() -> PluginHost {
        let mut host = PluginHost::default();
        host.register(plugin_spec(
            PathBuf::from("/tmp"),
            false,
            crate::config::PickerLayout::default(),
            Hooks::default(),
        ));
        host.load(PLUGIN_NAME);
        let picker = host.get_mut::<Picker>().unwrap();
        picker.open_tabs(vec![OpenTab {
            id: TabId(1),
            label: "alpha.rs".to_owned(),
            file: Some(PathBuf::from("/tmp/alpha.rs")),
            unsaved: false,
        }]);
        picker.choosing.list.set((4, 10, 40, 10));
        host
    }

    #[test]
    fn tab_list_keyboard_menu_viewport_guards_and_custom_keymaps() {
        let mut host = tab_picker_host();
        let mut registry = KeymapRegistry::new();
        register_feature_defaults(
            &mut registry,
            Features {
                file_tree: None,
                terminal: false,
            },
        );
        // Unbind default close keys (`d` and `<C-x>`) and rebind to `X`.
        let popup = |name: &str| (name == CONTEXT).then_some(FLOAT);
        let env = BindEnv {
            popup: &popup,
            is_command: None,
        };
        bind(&mut registry, CONTEXT, "d", Binding::Unmap, &env).unwrap();
        bind(&mut registry, CONTEXT, "<C-x>", Binding::Unmap, &env).unwrap();
        bind(
            &mut registry,
            CONTEXT,
            "X",
            Binding::To {
                action: CLOSE,
                desc: None,
            },
            &env,
        )
        .unwrap();

        let editor = EditorState::new();
        let m = KeyPress::new(KeyCode::Char('m'), KeyModifiers::NONE);

        // Sub-minimum viewport (5x10) refuses to open and emits a message.
        let reqs = host.handle_key(m, &editor, &registry, (5, 10)).unwrap();
        assert!(host.get::<Picker>().unwrap().choosing.menu.is_none());
        assert!(reqs.iter().any(|r| matches!(r, HostRequest::Message(_))));

        // Normal viewport opens menu with remapped hint `X` for Close.
        let _ = host.handle_key(m, &editor, &registry, (80, 24));
        let menu = host
            .get::<Picker>()
            .unwrap()
            .choosing
            .menu
            .as_ref()
            .unwrap();
        assert_eq!(
            menu.items.iter().find(|i| i.label == "Close").unwrap().key,
            "X"
        );

        // Shrinking below minimum width auto-closes the menu.
        assert!(
            host.get_mut::<Picker>()
                .unwrap()
                .clamp_menu_to_viewport(5, 10)
        );
        assert!(host.get::<Picker>().unwrap().choosing.menu.is_none());

        // Re-open, unbind `X` too, and verify Close still executes via navigation + Enter.
        bind(&mut registry, CONTEXT, "X", Binding::Unmap, &env).unwrap();
        let _ = host.handle_key(m, &editor, &registry, (80, 24));
        let close_idx = {
            let menu = host
                .get::<Picker>()
                .unwrap()
                .choosing
                .menu
                .as_ref()
                .unwrap();
            let idx = menu.items.iter().position(|i| i.label == "Close").unwrap();
            assert_eq!(menu.items[idx].key, "");
            idx
        };
        for _ in 0..close_idx {
            let _ = host.handle_key(
                KeyPress::new(KeyCode::Down, KeyModifiers::NONE),
                &editor,
                &registry,
                (80, 24),
            );
        }
        let reqs = host
            .handle_key(
                KeyPress::new(KeyCode::Enter, KeyModifiers::NONE),
                &editor,
                &registry,
                (80, 24),
            )
            .unwrap();
        assert!(host.get::<Picker>().unwrap().choosing.menu.is_none());
        assert!(reqs.iter().any(|r| matches!(
            r,
            HostRequest::CloseTab {
                tab: TabId(1),
                save: false
            }
        )));
    }
}
