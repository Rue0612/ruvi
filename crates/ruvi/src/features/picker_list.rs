//! A list that is all there when it opens: the help tags (`<leader>sh`), the
//! keys (`<leader>sk`) and the commands (`<leader>sc`), after snacks.nvim's
//! `help`, `keymaps` and `commands`.

use std::ops::Range;

use super::Picker;
use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;
use ruvi_tui::ui::KeyHint;

const LIST_KEYS: &[KeyHint] = &[("Enter", "choose"), ("Ctrl-n/p", "move"), ("Esc", "close")];
const THEME_LIST_KEYS: &[KeyHint] = &[
    ("Enter", "choose"),
    ("Ctrl-s", "save"),
    ("Ctrl-n/p", "move"),
    ("Esc", "close"),
];

/// One entry of a list.
pub(crate) struct ListItem {
    /// What it is, matched and highlighted.
    pub(crate) name: String,
    /// What it does, matched too.
    pub(crate) about: String,
    /// What choosing it asks of the host.
    pub(crate) request: HostRequest,
}

/// The entries of one list, best match first.
pub(crate) struct ListSource {
    title: &'static str,
    items: Vec<ListItem>,
    /// Columns of the names, so that what they do lines up.
    name_cols: usize,
    ranker: Ranker,
    hits: Vec<usize>,
}

impl ListSource {
    pub(crate) fn new(title: &'static str, items: Vec<ListItem>) -> Self {
        let longest = items.iter().map(|i| i.name.chars().count()).max();
        Self {
            title,
            name_cols: longest.unwrap_or(0).min(MAX_NAME_COLS),
            items,
            ranker: Ranker::new(),
            hits: Vec::new(),
        }
    }

    fn item(&self, index: usize) -> Option<&ListItem> {
        self.items.get(*self.hits.get(index)?)
    }

    fn row<'a>(&self, item: &'a ListItem, query: &str, ranker: &mut Ranker) -> Row<'a> {
        let matched = ranker.match_positions(&item.name, query);
        let mut spans: Vec<Span<'a>> = item
            .name
            .char_indices()
            .enumerate()
            .map(|(i, (at, ch))| {
                let role = match matched.binary_search(&i) {
                    Ok(_) => Role::Match,
                    Err(_) => Role::Text,
                };
                Span::new(&item.name[at..at + ch.len_utf8()], role)
            })
            .collect();
        let pad = self.name_cols.saturating_sub(item.name.chars().count()) + NAME_GAP;
        spans.push(Span::new(" ".repeat(pad), Role::Text));
        spans.push(Span::new(item.about.as_str(), Role::Muted));
        Row {
            spans,
            ..Row::default()
        }
    }
}

impl Picker {
    /// Shows the picker over the themes, on the row of the one in use.
    pub(crate) fn open_themes(&mut self, command: &'static str, items: Vec<ListItem>, row: usize) {
        self.open_list(command, "Themes", items);
        // No text is typed yet, so the rows are in the list's own order.
        self.selected = row;
    }

    /// The theme selected in the list of themes, for the screen to show.
    pub(crate) fn selected_theme(&self) -> Option<&str> {
        match &self.source_as::<ListSource>()?.item(self.selected)?.request {
            HostRequest::UseTheme(name) => Some(name),
            _ => None,
        }
    }

    /// Says `about` beside the selected row of a fixed list.
    pub(crate) fn describe_selected(&mut self, about: String) {
        let selected = self.selected;
        let Some(list) = self.source_as_mut::<ListSource>() else {
            return;
        };
        if let Some(&item) = list.hits.get(selected) {
            list.items[item].about = about;
        }
    }
}

/// The widest the column of names grows.
const MAX_NAME_COLS: usize = 32;
/// Blank columns between a name and what it does.
const NAME_GAP: usize = 2;

impl PickerSource for ListSource {
    fn title(&self) -> &'static str {
        self.title
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.items.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        DisplayState::Ready
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        if self.lists_themes() {
            THEME_LIST_KEYS
        } else {
            LIST_KEYS
        }
    }

    /// Matches on the name come before matches on what the entry does.
    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(bool, i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                if let Some(score) = ranker.score(&item.name, query) {
                    return Some((true, score, i));
                }
                ranker
                    .score(&item.about, query)
                    .map(|score| (false, score, i))
            })
            .collect();
        // Ties keep the list's own order.
        scored.sort_by_key(|&(name, score, _)| std::cmp::Reverse((name, score)));
        self.hits = scored.into_iter().map(|(_, _, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::new();
        self.hits
            .iter()
            .skip(range.start)
            .take(range.len())
            .filter_map(|&i| self.items.get(i))
            .map(|item| self.row(item, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        self.item(index).map(|item| item.request.clone())
    }

    fn save(&self, index: usize) -> Option<HostRequest> {
        match &self.item(index)?.request {
            HostRequest::UseTheme(name) => Some(HostRequest::ApplyTheme {
                name: name.clone(),
                save: true,
            }),
            _ => None,
        }
    }

    fn lists_themes(&self) -> bool {
        let first = self.items.first();
        first.is_some_and(|item| matches!(item.request, HostRequest::UseTheme(_)))
    }

    /// Only the help has a text; a key and a command are all in their row.
    fn previews(&self) -> bool {
        let first = self.items.first();
        first.is_some_and(|item| matches!(item.request, HostRequest::Help(_)))
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        match &self.item(index)?.request {
            HostRequest::Help(tag) => Some(Subject::Help(tag.clone())),
            _ => None,
        }
    }
}
