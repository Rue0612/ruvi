//! The menu of a right click: a small block at the pointer that lists actions
//! in groups, each with its key. A place that wants one supplies the groups of
//! items and where it was asked for; drawing and hit testing are the
//! frontend's.

/// One action of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    /// What it does (`Close`).
    pub label: String,
    /// Its key, in Vim notation (`d`, `<CR>`), shown beside the label.
    pub key: String,
}

impl MenuItem {
    #[must_use]
    pub fn new(label: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            key: key.into(),
        }
    }
}

/// A key or a click, as the menu understands it. The place decides which of
/// its keys mean what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuInput {
    Up,
    Down,
    /// Takes the highlighted item.
    Accept,
    /// A key in Vim notation; it takes the item it belongs to.
    Key(String),
    /// A click on an item.
    Click(usize),
    Cancel,
}

/// What an input did to the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOutcome {
    /// Still open.
    Open,
    /// The item at this index was taken; the menu is over.
    Chosen(usize),
    /// Left without a choice.
    Closed,
}

/// Items that belong together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuGroup {
    /// What they are (`LSP`), written on the line above them.
    pub name: Option<String>,
    pub items: Vec<MenuItem>,
}

impl MenuGroup {
    #[must_use]
    pub fn new(name: Option<&str>, items: Vec<MenuItem>) -> Self {
        Self {
            name: name.map(str::to_owned),
            items,
        }
    }
}

/// A line of the menu that separates groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuLine {
    /// The index of the item it is above.
    pub above: usize,
    pub name: Option<String>,
}

/// An open menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    /// Every item, in the order shown.
    pub items: Vec<MenuItem>,
    /// The lines between groups, top to bottom.
    pub lines: Vec<MenuLine>,
    /// The highlighted item.
    pub selected: usize,
    /// First visible item index when the menu scrolls vertically.
    pub scroll: usize,
    /// The pointer's `(row, column)` on the screen.
    pub at: (u16, u16),
}

impl ContextMenu {
    /// A menu of `groups`, asked for at `at`. Empty groups are left out. A
    /// group after the first has a line above it, and so does a named first
    /// group. A menu of one group has nothing to tell apart, so no line.
    #[must_use]
    pub fn new(groups: Vec<MenuGroup>, at: (u16, u16)) -> Self {
        let mut items: Vec<MenuItem> = Vec::new();
        let mut lines = Vec::new();
        let groups: Vec<MenuGroup> = groups
            .into_iter()
            .filter(|group| !group.items.is_empty())
            .collect();
        let several = groups.len() > 1;
        for group in groups {
            if several && (!items.is_empty() || group.name.is_some()) {
                lines.push(MenuLine {
                    above: items.len(),
                    name: group.name,
                });
            }
            items.extend(group.items);
        }
        Self {
            items,
            lines,
            selected: 0,
            scroll: 0,
            at,
        }
    }

    /// Returns the top visible item index so `selected` stays within `visible` rows.
    #[must_use]
    pub fn scroll_for(&self, visible: usize) -> usize {
        if visible == 0 || self.items.len() <= visible {
            return 0;
        }
        let max_scroll = self.items.len() - visible;
        let mut scroll = self.scroll.min(max_scroll);
        if self.selected < scroll {
            scroll = self.selected;
        } else if self.selected >= scroll + visible {
            scroll = self.selected + 1 - visible;
        }
        scroll
    }

    /// Updates [`Self::scroll`] so `selected` stays visible within `visible` rows.
    pub fn sync_scroll(&mut self, visible: usize) {
        self.scroll = self.scroll_for(visible);
    }

    /// Returns `true` when `prefix` strictly starts at least one item key and
    /// does not already match an item key exactly.
    #[must_use]
    pub fn has_key_prefix(&self, prefix: &str) -> bool {
        !prefix.is_empty()
            && self
                .items
                .iter()
                .any(|item| item.key != prefix && item.key.starts_with(prefix))
            && !self.items.iter().any(|item| item.key == prefix)
    }

    /// Applies `input`.
    pub fn input(&mut self, input: &MenuInput) -> MenuOutcome {
        let count = self.items.len();
        match input {
            MenuInput::Up if count > 0 => self.selected = (self.selected + count - 1) % count,
            MenuInput::Down if count > 0 => self.selected = (self.selected + 1) % count,
            MenuInput::Accept if self.selected < count => {
                return MenuOutcome::Chosen(self.selected);
            }
            MenuInput::Click(index) if *index < count => return MenuOutcome::Chosen(*index),
            MenuInput::Key(key) if !key.is_empty() => {
                if let Some(index) = self.items.iter().position(|item| item.key == *key) {
                    return MenuOutcome::Chosen(index);
                }
            }
            MenuInput::Cancel => return MenuOutcome::Closed,
            _ => {}
        }
        MenuOutcome::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(name: Option<&str>, label: &str, key: &str) -> MenuGroup {
        MenuGroup::new(name, vec![MenuItem::new(label, key)])
    }

    fn menu() -> ContextMenu {
        let empty = MenuGroup::new(Some("None"), Vec::new());
        let go = group(None, "Go", "<CR>");
        ContextMenu::new(vec![go, empty, group(Some("Close"), "Close", "d")], (3, 4))
    }

    fn lines(groups: Vec<MenuGroup>) -> Vec<(usize, Option<String>)> {
        let menu = ContextMenu::new(groups, (0, 0));
        menu.lines.into_iter().map(|l| (l.above, l.name)).collect()
    }

    #[test]
    fn each_group_after_the_first_has_a_named_line_above_it() {
        let menu = menu();
        assert_eq!(menu.lines.len(), 1);
        assert_eq!(menu.lines[0].above, 1);
        assert_eq!(menu.lines[0].name.as_deref(), Some("Close"));
    }

    #[test]
    fn a_named_first_group_has_a_line_only_beside_others() {
        let edit = || group(Some("Edit"), "Paste", "p");
        assert_eq!(lines(vec![edit()]), Vec::new());
        let two = lines(vec![edit(), group(Some("LSP"), "Rename", "grn")]);
        assert_eq!(
            two,
            [(0, Some("Edit".to_owned())), (1, Some("LSP".to_owned()))]
        );
    }

    #[test]
    fn moving_wraps_and_accept_takes_the_highlighted_item() {
        let mut menu = menu();
        assert_eq!(menu.input(&MenuInput::Up), MenuOutcome::Open);
        assert_eq!(menu.input(&MenuInput::Accept), MenuOutcome::Chosen(1));
        assert_eq!(menu.input(&MenuInput::Down), MenuOutcome::Open);
        assert_eq!(menu.input(&MenuInput::Accept), MenuOutcome::Chosen(0));
    }

    #[test]
    fn a_key_or_a_click_takes_its_item_and_others_do_nothing() {
        let mut menu = menu();
        let key = |k: &str| MenuInput::Key(k.to_owned());
        assert_eq!(menu.input(&key("d")), MenuOutcome::Chosen(1));
        assert_eq!(menu.input(&key("z")), MenuOutcome::Open);
        assert_eq!(menu.input(&MenuInput::Click(0)), MenuOutcome::Chosen(0));
        assert_eq!(menu.input(&MenuInput::Click(9)), MenuOutcome::Open);
        assert_eq!(menu.input(&MenuInput::Cancel), MenuOutcome::Closed);
    }

    #[test]
    fn scroll_for_keeps_selected_item_in_visible_window() {
        let items: Vec<MenuItem> = (0..8)
            .map(|i| MenuItem::new(format!("Item {i}"), ""))
            .collect();
        let mut menu = ContextMenu::new(vec![MenuGroup::new(None, items)], (0, 0));
        assert_eq!(menu.scroll_for(4), 0);

        menu.selected = 5;
        menu.sync_scroll(4);
        assert_eq!(menu.scroll, 2);
        assert_eq!(menu.scroll_for(4), 2);

        menu.selected = 1;
        menu.sync_scroll(4);
        assert_eq!(menu.scroll, 1);

        // Unbound items with blank keys never match an empty key input.
        assert_eq!(
            menu.input(&MenuInput::Key(String::new())),
            MenuOutcome::Open
        );
        assert_eq!(menu.input(&MenuInput::Accept), MenuOutcome::Chosen(1));
    }
}
