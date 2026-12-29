//! The file tree's menu of a right click: the entry's actions, each with the
//! tree's key for it.

use ruvi_core::overlays::{ContextMenu, MenuGroup, MenuInput, MenuItem, MenuOutcome};
use ruvi_modal::{Action, KeymapRegistry};
use ruvi_modal::{CommandId, KeyCode, KeyPress, KeyResolution, KeyScope, KeySequence};
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, context_menu_area, context_menu_item_at};

use super::{FileTree, FileTreeOutcome, KEYS_POPUP};

fn key_hint(
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
    fallback: &str,
    command: &str,
) -> String {
    let mut bound: Vec<String> = Vec::new();
    for scope in scopes {
        for entry in registry.entries_for_scope(scope) {
            if matches!(&entry.action, Action::Custom(c) if c.as_str() == command)
                && registry.resolve_exact(scopes, &entry.sequence.0).as_ref() == Some(&entry.action)
            {
                let notation = entry.sequence.to_notation();
                if !bound.contains(&notation) {
                    bound.push(notation);
                }
            }
        }
    }
    if bound.iter().any(|b| b == fallback) {
        return fallback.to_owned();
    }
    if let Some(def) = KEYS_POPUP
        .iter()
        .filter(|d| d.action == command)
        .find(|d| bound.iter().any(|b| b == d.keys))
    {
        return def.keys.to_owned();
    }
    bound.pop().unwrap_or_default()
}

const TOO_SMALL_MSG: &str = "Terminal too small for context menu";

/// A group's name and actions: label, default fallback key, command.
type Group = (
    Option<&'static str>,
    &'static [(&'static str, &'static str, &'static str)],
);

/// What the menu offers.
const MENU: [Group; 4] = [
    (None, &[("Open", "<CR>", "file_tree.activate")]),
    (
        Some("File"),
        &[
            ("New file", "a", "file_tree.create"),
            ("Rename", "r", "file_tree.rename"),
        ],
    ),
    (
        Some("Clipboard"),
        &[
            ("Copy", "c", "file_tree.copy"),
            ("Cut", "x", "file_tree.cut"),
            ("Paste", "p", "file_tree.paste"),
            ("Copy path", "y", "file_tree.yank_path"),
        ],
    ),
    (None, &[("Move to trash", "d", "file_tree.delete")]),
];

impl FileTree {
    /// Records the latest terminal dimensions for menu viewport checks.
    pub(super) fn set_term_size(&self, size: (u16, u16)) {
        if size.0 > 0 && size.1 > 0 {
            self.last_term_size.set(size);
        }
    }

    fn menu_groups(&self, registry: Option<&KeymapRegistry>) -> Vec<MenuGroup> {
        let scopes = [KeyScope::Popup(self.float_id())];
        MENU.iter()
            .map(|&(name, items)| {
                let items = items
                    .iter()
                    .map(|&(label, fallback, command)| {
                        let key = match registry {
                            Some(reg) => key_hint(reg, &scopes, fallback, command),
                            None => fallback.to_owned(),
                        };
                        MenuItem::new(label, key)
                    })
                    .collect();
                MenuGroup::new(name, items)
            })
            .collect()
    }

    /// Opens the menu of the selected entry at `at` if it fits `screen`.
    pub(super) fn open_menu(
        &mut self,
        at: (u16, u16),
        screen: (u16, u16),
        registry: Option<&KeymapRegistry>,
    ) -> FileTreeOutcome {
        self.set_term_size(screen);
        self.menu_pending.clear();
        let menu = ContextMenu::new(self.menu_groups(registry), at);
        if context_menu_area(&menu, screen.0, screen.1).is_none() {
            self.menu = None;
            let msg = TOO_SMALL_MSG.to_owned();
            self.set_notice(msg.clone());
            return FileTreeOutcome::Message(msg);
        }
        self.menu = Some(menu);
        FileTreeOutcome::None
    }

    /// Opens the context menu anchored at the currently selected entry row.
    pub fn open_menu_at_selected(&mut self, registry: &KeymapRegistry) -> FileTreeOutcome {
        if !self.open || self.entries.is_empty() {
            return FileTreeOutcome::None;
        }
        let (cols, rows) = self.last_term_size.get();
        let layout = self.layout(cols, rows);
        let list_rows = usize::from(layout.list.height).max(1);
        let scroll = self.scroll_for(list_rows);
        let rel = self
            .selected
            .saturating_sub(scroll)
            .min(list_rows.saturating_sub(1));
        let row = layout
            .list
            .row
            .saturating_add(u16::try_from(rel).unwrap_or(0));
        let col = layout
            .list
            .col
            .saturating_add(1)
            .min(cols.saturating_sub(1));
        self.open_menu((row, col), (cols, rows), Some(registry))
    }

    /// Closes an open context menu if it no longer fits `(cols, rows)`.
    /// Returns `true` when an open menu was closed.
    pub fn clamp_menu_to_viewport(&mut self, cols: u16, rows: u16) -> bool {
        self.set_term_size((cols, rows));
        let Some(menu) = self.menu.as_mut() else {
            return false;
        };
        if let Some(area) = context_menu_area(menu, cols, rows) {
            menu.sync_scroll(area.visible_items());
            false
        } else {
            self.menu = None;
            self.menu_pending.clear();
            self.set_notice("Context menu closed: terminal too small".to_owned());
            true
        }
    }

    /// Closes an open context menu if the terminal has shrunk below its
    /// minimum renderable size.
    pub(super) fn dismiss_unrenderable_menu(&mut self, screen: (u16, u16)) {
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| context_menu_area(menu, screen.0, screen.1).is_none())
        {
            self.menu = None;
            self.menu_pending.clear();
        }
    }

    /// Whether the menu is open.
    #[must_use]
    pub const fn menu(&self) -> Option<&ContextMenu> {
        self.menu.as_ref()
    }

    fn menu_input(&mut self, input: &MenuInput) -> FileTreeOutcome {
        let screen = self.last_term_size.get();
        let Some(menu) = self.menu.as_mut() else {
            return FileTreeOutcome::None;
        };
        match menu.input(input) {
            MenuOutcome::Open => {
                if let Some(area) = context_menu_area(menu, screen.0, screen.1) {
                    menu.sync_scroll(area.visible_items());
                }
                FileTreeOutcome::None
            }
            MenuOutcome::Closed => {
                self.menu = None;
                self.menu_pending.clear();
                FileTreeOutcome::None
            }
            MenuOutcome::Chosen(index) => {
                self.menu = None;
                self.menu_pending.clear();
                MENU.iter()
                    .flat_map(|(_, items)| items.iter())
                    .nth(index)
                    .map_or(FileTreeOutcome::None, |(_, _, command)| {
                        self.handle_command(&CommandId::new(*command))
                    })
            }
        }
    }

    /// A key while the menu is open: the tree's own keys move and leave it.
    pub(super) fn menu_key(&mut self, key: KeyPress, registry: &KeymapRegistry) -> FileTreeOutcome {
        let (cols, rows) = self.last_term_size.get();
        if self.clamp_menu_to_viewport(cols, rows) {
            return FileTreeOutcome::Message("Context menu closed: terminal too small".to_owned());
        }
        let key = key.normalized();
        let started = !self.menu_pending.is_empty();
        self.menu_pending
            .push_str(&KeySequence(vec![key]).to_notation());
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| menu.has_key_prefix(&self.menu_pending))
        {
            return FileTreeOutcome::None;
        }
        let typed = std::mem::take(&mut self.menu_pending);
        let command = if started {
            None
        } else {
            match registry.resolve(&[KeyScope::Popup(self.float_id())], &[key]) {
                KeyResolution::Exact(Action::Custom(command)) => Some(command),
                _ => None,
            }
        };
        let input = match command.as_ref().map(CommandId::as_str) {
            Some("file_tree.down") => MenuInput::Down,
            Some("file_tree.up") => MenuInput::Up,
            Some("file_tree.close") => MenuInput::Cancel,
            _ if key.code == KeyCode::Esc => MenuInput::Cancel,
            _ if key.code == KeyCode::Enter => MenuInput::Accept,
            _ if key.code == KeyCode::Down => MenuInput::Down,
            _ if key.code == KeyCode::Up => MenuInput::Up,
            _ => MenuInput::Key(typed),
        };
        self.menu_input(&input)
    }

    /// A click while the menu is open: on an item it takes it, beside the
    /// menu it only leaves it. Other mouse events do nothing.
    pub(super) fn menu_mouse(
        &mut self,
        mouse: MouseEvent,
        screen: (u16, u16),
    ) -> Option<FileTreeOutcome> {
        if mouse.kind != MouseKind::Down(MouseButton::Left) {
            return None;
        }
        let input = self
            .menu
            .as_ref()
            .and_then(|menu| context_menu_item_at(menu, screen, (mouse.row, mouse.column)))
            .map_or(MenuInput::Cancel, MenuInput::Click);
        Some(self.menu_input(&input))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ruvi_core::editor::FloatId;
    use ruvi_tui::ui::{CellGrid, KeyModifiers, UiTheme};

    use super::*;

    fn mouse(kind: MouseKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    /// Screen row of the entry `name` in an 80x24 grid, from the drawn popup.
    fn row_of(tree: &FileTree, name: &str) -> u16 {
        let mut grid = CellGrid::new(80, 24);
        tree.render_into_grid(&mut grid, &UiTheme::default());
        let found = (0..24).find(|&row| {
            let line: String = (0..80)
                .filter_map(|col| grid.get(row, col))
                .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_string())
                .collect();
            line.contains(name)
        });
        found.expect("entry is drawn")
    }

    #[test]
    fn a_right_click_opens_the_menu_of_the_entry_and_clicks_leave_in_turn() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("alpha.rs"), "").unwrap();
        fs::write(dir.path().join("beta.rs"), "").unwrap();
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
        tree.open(None);
        let row = row_of(&tree, "beta.rs");

        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Right), 20, row), 80, 24);
        assert_eq!(
            tree.selected_path(),
            Some(dir.path().join("beta.rs").as_path())
        );
        let menu = tree.menu().expect("a right click opens the menu");
        assert!(menu.items.iter().any(|item| item.label == "Rename"));

        // A click beside the menu only leaves it; the next one closes the tree.
        tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 2, 1), 80, 24);
        assert!(tree.menu().is_none() && tree.is_open());
        let wheel = tree.handle_mouse(mouse(MouseKind::ScrollUp, 20, row), 80, 24);
        assert_eq!(wheel, Some(FileTreeOutcome::None));
        let outside = tree.handle_mouse(mouse(MouseKind::Down(MouseButton::Left), 2, 1), 80, 24);
        assert_eq!(outside, Some(FileTreeOutcome::Close));
        assert!(!tree.is_open());
    }

    #[test]
    fn keyboard_trigger_viewport_guards_and_custom_keymaps_work() {
        use ruvi_modal::keymap_spec::{BindEnv, Binding, bind};

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("alpha.rs"), "").unwrap();
        let float_id = FloatId(1);
        let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
        tree.open(None);

        let mut registry = KeymapRegistry::new();
        let popup = |name: &str| (name == "file_tree").then_some(float_id);
        let env = BindEnv {
            popup: &popup,
            is_command: None,
        };
        for row in KEYS_POPUP {
            let _ = bind(
                &mut registry,
                row.context,
                row.keys,
                Binding::To {
                    action: row.action,
                    desc: Some(row.desc),
                },
                &env,
            );
        }

        // Remap file_tree.rename -> R and unbind file_tree.copy.
        bind(&mut registry, "file_tree", "r", Binding::Unmap, &env).unwrap();
        bind(
            &mut registry,
            "file_tree",
            "R",
            Binding::To {
                action: "file_tree.rename",
                desc: None,
            },
            &env,
        )
        .unwrap();
        bind(&mut registry, "file_tree", "c", Binding::Unmap, &env).unwrap();

        // Sub-minimum viewport (5x10) refuses to open and reports a notice.
        tree.set_term_size((5, 10));
        let outcome = tree.open_menu_at_selected(&registry);
        assert!(matches!(outcome, FileTreeOutcome::Message(_)));
        assert!(tree.menu().is_none());

        // Compact 30x6 viewport fits and opens with live hints.
        tree.set_term_size((30, 6));
        let _ = tree.open_menu_at_selected(&registry);
        let menu = tree.menu().expect("compact menu opens");
        let rename = menu.items.iter().find(|i| i.label == "Rename").unwrap();
        let copy = menu.items.iter().find(|i| i.label == "Copy").unwrap();
        assert_eq!(rename.key, "R");
        assert_eq!(copy.key, "");

        // Shrinking below minimum width auto-closes the menu.
        assert!(tree.clamp_menu_to_viewport(5, 10));
        assert!(tree.menu().is_none());

        // Re-open at 80x24 and trigger unbound "Copy" via navigation + Enter.
        tree.set_term_size((80, 24));
        let _ = tree.open_menu_at_selected(&registry);
        let copy_idx = tree
            .menu()
            .unwrap()
            .items
            .iter()
            .position(|i| i.label == "Copy")
            .unwrap();
        for _ in 0..copy_idx {
            let _ = tree.menu_key(
                KeyPress::new(KeyCode::Down, ruvi_modal::KeyModifiers::NONE),
                &registry,
            );
        }
        let chosen = tree.menu_key(
            KeyPress::new(KeyCode::Enter, ruvi_modal::KeyModifiers::NONE),
            &registry,
        );
        assert!(tree.menu().is_none());
        assert!(matches!(chosen, FileTreeOutcome::Message(_)));
    }

    #[test]
    fn degenerate_viewport_declines_and_clears_file_tree_menu() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("alpha.rs"), "").unwrap();
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
        tree.open(None);

        // Declines to open on a sub-minimum viewport.
        let _ = tree.open_menu((0, 0), (4, 10), None);
        assert!(tree.menu().is_none());

        // Opens on a normal viewport, then clears when viewport shrinks.
        let _ = tree.open_menu((0, 0), (80, 24), None);
        assert!(tree.menu().is_some());
        tree.dismiss_unrenderable_menu((5, 0));
        assert!(tree.menu().is_none());
    }
}
