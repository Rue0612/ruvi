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

/// An open menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    /// Every item, in the order shown.
    pub items: Vec<MenuItem>,
    /// Indices into `items` that start a group: a line goes above each.
    pub group_starts: Vec<usize>,
    /// The highlighted item.
    pub selected: usize,
    /// The pointer's `(row, column)` on the screen.
    pub at: (u16, u16),
}

impl ContextMenu {
    /// A menu of `groups`, asked for at `at`. Empty groups are left out.
    #[must_use]
    pub fn new(groups: Vec<Vec<MenuItem>>, at: (u16, u16)) -> Self {
        let mut items: Vec<MenuItem> = Vec::new();
        let mut group_starts = Vec::new();
        for group in groups.into_iter().filter(|group| !group.is_empty()) {
            if !items.is_empty() {
                group_starts.push(items.len());
            }
            items.extend(group);
        }
        Self {
            items,
            group_starts,
            selected: 0,
            at,
        }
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
            MenuInput::Key(key) => {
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

    fn menu() -> ContextMenu {
        let go = vec![MenuItem::new("Go", "<CR>")];
        let close = vec![MenuItem::new("Close", "d")];
        ContextMenu::new(vec![go, Vec::new(), close], (3, 4))
    }

    #[test]
    fn each_group_after_the_first_has_a_line_above_it() {
        assert_eq!(menu().group_starts, [1]);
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
}
