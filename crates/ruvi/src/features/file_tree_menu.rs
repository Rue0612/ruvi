//! The file tree's menu of a right click or of its key: the entry's actions,
//! each with the tree's key for it.

use ruvi_core::overlays::{ContextMenu, MenuGroup, MenuInput, MenuItem, MenuOutcome};
use ruvi_modal::{Action, KeymapRegistry};
use ruvi_modal::{CommandId, KeyCode, KeyPress, KeyResolution, KeyScope, KeySequence};
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, context_menu_area, context_menu_item_at};

use super::{FileTree, FileTreeOutcome};

/// A group's name and actions: label, key shown, command.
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
    /// Opens the menu of the selected entry at `(row, col)` if the terminal is
    /// large enough to render it.
    pub(super) fn open_menu(&mut self, at: (u16, u16), screen: (u16, u16)) {
        let groups = MENU
            .iter()
            .map(|&(name, items)| {
                let items = items
                    .iter()
                    .map(|&(label, key, _)| MenuItem::new(label, key))
                    .collect();
                MenuGroup::new(name, items)
            })
            .collect();
        let menu = ContextMenu::new(groups, at);
        self.menu = context_menu_area(&menu, screen.0, screen.1).map(|_| menu);
    }

    /// Opens the menu of the selected entry at its name.
    pub(super) fn open_menu_by_key(&mut self, screen: (u16, u16)) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let list = self.layout(screen.0, screen.1).list;
        let name = self.name_col(entry).min(list.width.saturating_sub(1));
        let scroll = self.scroll_for(usize::from(list.height));
        let row = u16::try_from(self.selected.saturating_sub(scroll)).unwrap_or(0);
        self.clear_status();
        self.open_menu((list.row + row, list.col + name), screen);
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
        }
    }

    /// Whether the menu is open.
    #[must_use]
    pub const fn menu(&self) -> Option<&ContextMenu> {
        self.menu.as_ref()
    }

    fn menu_input(&mut self, input: &MenuInput) -> FileTreeOutcome {
        let Some(menu) = self.menu.as_mut() else {
            return FileTreeOutcome::None;
        };
        match menu.input(input) {
            MenuOutcome::Open => FileTreeOutcome::None,
            MenuOutcome::Closed => {
                self.menu = None;
                FileTreeOutcome::None
            }
            MenuOutcome::Chosen(index) => {
                self.menu = None;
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
        let key = key.normalized();
        let command = match registry.resolve(&[KeyScope::Popup(self.float_id())], &[key]) {
            KeyResolution::Exact(Action::Custom(command)) => Some(command),
            _ => None,
        };
        let input = match command.as_ref().map(CommandId::as_str) {
            Some("file_tree.down") => MenuInput::Down,
            Some("file_tree.up") => MenuInput::Up,
            Some("file_tree.close") => MenuInput::Cancel,
            _ if key.code == KeyCode::Esc => MenuInput::Cancel,
            _ if key.code == KeyCode::Enter => MenuInput::Accept,
            _ => MenuInput::Key(KeySequence(vec![key]).to_notation()),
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
    fn its_key_opens_the_menu_under_the_selected_entry() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("alpha.rs"), "").unwrap();
        fs::write(dir.path().join("beta.rs"), "").unwrap();
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
        tree.open_menu_by_key((80, 24));
        assert!(tree.menu().is_none(), "a closed tree has no entry");
        tree.open(None);
        tree.handle_command(&CommandId::new("file_tree.down"));
        let row = row_of(&tree, "beta.rs");
        let outcome = tree.handle_command(&CommandId::new("file_tree.menu"));
        assert_eq!(outcome, FileTreeOutcome::OpenMenu);
        tree.open_menu_by_key((80, 24));
        assert_eq!(tree.menu().map(|menu| menu.at.0), Some(row));
    }

    #[test]
    fn degenerate_viewport_declines_and_clears_file_tree_menu() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("alpha.rs"), "").unwrap();
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
        tree.open(None);

        // Declines to open on a sub-minimum viewport.
        tree.open_menu((0, 0), (4, 10));
        assert!(tree.menu().is_none());

        // Opens on a normal viewport, then clears when viewport shrinks.
        tree.open_menu((0, 0), (80, 24));
        assert!(tree.menu().is_some());
        tree.dismiss_unrenderable_menu((5, 0));
        assert!(tree.menu().is_none());
    }
}
