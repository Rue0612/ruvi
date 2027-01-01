//! A list that opens ready to choose (the open tabs): its keys, set under
//! `[keymaps.tab_list]`, the search that `/` starts, and the menu of a row.

use std::cell::Cell;

use ruvi_core::editor::{FloatId, TabId};
use ruvi_core::overlays::{ContextMenu, MenuGroup, MenuInput, MenuItem, MenuOutcome};
use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{Action, KeyCode, KeyPress, KeyScope, KeySequence};
use ruvi_tui::ui::{
    CellGrid, KeyHint, MouseButton, MouseEvent, MouseKind, UiTheme, context_menu_area,
    context_menu_item_at, draw_context_menu,
};

use super::Picker;
use super::source::PickerSource;
use crate::plugin::{HostRequest, PluginContext};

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
const OPEN_MENU: &str = "tab_list.menu";
const DOWN: &str = "tab_list.down";
const UP: &str = "tab_list.up";
const LEAVE: &str = "tab_list.leave";

/// A group's name and actions: label, key shown, command.
type Group = (
    Option<&'static str>,
    &'static [(&'static str, &'static str, &'static str)],
);

/// What the menu of a row offers.
const MENU: [Group; 2] = [
    (None, &[("Go to tab", "<CR>", GO)]),
    (
        None,
        &[("Save and close", "x", SAVE_CLOSE), ("Close", "d", CLOSE)],
    ),
];

fn menu_groups() -> Vec<MenuGroup> {
    MENU.iter()
        .map(|&(name, items)| {
            let items = items
                .iter()
                .map(|&(label, key, _)| MenuItem::new(label, key))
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
    row("m", OPEN_MENU, "Open the tab's menu"),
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

    fn dismiss_unrenderable_menu(&mut self, screen: (u16, u16)) {
        if self
            .choosing
            .menu
            .as_ref()
            .is_some_and(|menu| context_menu_area(menu, screen.0, screen.1).is_none())
        {
            self.choosing.menu = None;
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
        let action = cx.registry.resolve_exact(&[KeyScope::Popup(FLOAT)], &[key]);
        let command = match &action {
            Some(Action::Custom(command)) => Some(command.as_str()),
            _ => None,
        };
        if self.choosing.menu.is_some() {
            let input = match command {
                Some(DOWN) => MenuInput::Down,
                Some(UP) => MenuInput::Up,
                Some(LEAVE) => MenuInput::Cancel,
                Some(GO) => MenuInput::Accept,
                _ => MenuInput::Key(KeySequence(vec![key]).to_notation()),
            };
            self.menu_input(&input, cx);
        } else if let Some(command) = command {
            self.run_choice(command, cx);
        }
        true
    }

    fn menu_input(&mut self, input: &MenuInput, cx: &mut PluginContext<'_>) {
        let Some(menu) = self.choosing.menu.as_mut() else {
            return;
        };
        match menu.input(input) {
            MenuOutcome::Open => {}
            MenuOutcome::Closed => self.choosing.menu = None,
            MenuOutcome::Chosen(index) => {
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
            OPEN_MENU => self.open_menu(self.selected_at(), cx.term_size),
            DOWN => self.move_selection(1),
            UP => self.move_selection(-1),
            LEAVE => self.close(),
            _ => {}
        }
    }

    /// Opens the menu of the selected row at `(row, col)`, when there is a row
    /// and the screen has room.
    fn open_menu(&mut self, at: (u16, u16), screen: (u16, u16)) {
        let menu = ContextMenu::new(menu_groups(), at);
        let fits = context_menu_area(&menu, screen.0, screen.1).is_some();
        self.choosing.menu = (fits && self.selected < self.len()).then_some(menu);
    }

    /// The first cell of the selected row, as `(row, col)`.
    fn selected_at(&self) -> (u16, u16) {
        let (top, left, _, rows) = self.choosing.list.get();
        let offset = self.selected.saturating_sub(self.scroll.get());
        let offset = offset.min(rows.saturating_sub(1));
        (top + u16::try_from(offset).unwrap_or(0), left)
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
                    let screen = self.choosing.screen.get();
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
                if let Some(index) = self.row_at(mouse) {
                    self.selected = index;
                    self.choosing.searching = false;
                    self.open_menu(at, cx.term_size);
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
