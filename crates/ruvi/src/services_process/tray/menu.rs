//! What the menu of the icon holds.

use super::super::table::{Project, ProjectState};

pub(super) const ROOT: i32 = 0;
const HEADER: i32 = 1;
const UPPER_LINE: i32 = 2;
const LOWER_LINE: i32 = 3;
/// Ends the services, from `Quit` itself or from below it.
pub(super) const QUIT: i32 = 4;
/// `Quit…`, which only opens [`QUIT`] while there is something to lose.
const ASK: i32 = 5;
const FIRST_ROW: i32 = 100;
/// The most projects it lists, and the most letters of a name.
const MAX_ROWS: usize = 32;
const MAX_NAME: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub id: i32,
    /// Empty for a line between items.
    pub label: String,
    pub enabled: bool,
    pub children: Vec<Item>,
}

impl Item {
    fn new(id: i32, label: &str, enabled: bool) -> Self {
        Self {
            id,
            label: label.to_owned(),
            enabled,
            children: Vec::new(),
        }
    }

    fn line(id: i32) -> Self {
        Self::new(id, "", false)
    }

    pub(super) fn find(&self, id: i32) -> Option<&Self> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(id))
    }

    /// It and everything in it.
    pub(super) fn all(&self) -> Vec<&Self> {
        let below = self.children.iter().flat_map(Self::all);
        std::iter::once(self).chain(below).collect()
    }
}

/// The whole menu for `projects`.
pub(super) fn menu(projects: &[Project]) -> Item {
    let mut items = vec![Item::new(HEADER, "Running in the background", false)];
    if !projects.is_empty() {
        items.push(Item::line(UPPER_LINE));
    }
    let rows = projects.iter().take(MAX_ROWS).zip(FIRST_ROW..);
    items.extend(rows.map(|(project, id)| {
        let state = match project.state {
            ProjectState::Idle => "idle",
            ProjectState::Running => "running",
            ProjectState::Working => "working",
        };
        let label = format!("{}: {state}", label_name(&project.name));
        Item::new(id, &label, false)
    }));
    items.push(Item::line(LOWER_LINE));
    items.push(quit(projects));
    let mut root = Item::new(ROOT, "", true);
    root.children = items;
    root
}

fn quit(projects: &[Project]) -> Item {
    let sure = match projects.iter().map(|project| project.state).max() {
        None | Some(ProjectState::Idle) => return Item::new(QUIT, "Quit", true),
        Some(ProjectState::Running) => "Stop the services and quit",
        Some(ProjectState::Working) => "Stop the agents and quit",
    };
    let mut ask = Item::new(ASK, "Quit…", true);
    ask.children = vec![Item::new(QUIT, sure, true)];
    ask
}

/// A folder's name is whatever a repository is called: no control characters,
/// nothing that turns the text around, and `_` doubled, which would mark the
/// letter after it as a shortcut.
fn label_name(name: &str) -> String {
    let shown = name.chars().filter(|c| {
        !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    });
    shown.take(MAX_NAME).collect::<String>().replace('_', "__")
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
