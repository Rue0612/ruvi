//! The open tabs (`<leader><leader>`), after snacks.nvim's `buffers`.

use std::ops::Range;
use std::path::Path;

use ruvi_core::editor::{OpenTab, TabId};

use super::files::path_spans;
use super::recent::shown_path;
use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use super::{Picker, TABS_COMMAND};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;
use ruvi_tui::ui::KeyHint;

const OPEN_KEYS: &[KeyHint] = &[
    ("Enter", "go"),
    ("d", "close"),
    ("x", "save and close"),
    ("/", "search"),
    ("Esc", "leave"),
];

impl Picker {
    /// The tab to show behind the list: the one selected in it.
    pub(crate) fn peeked_tab(&self) -> Option<TabId> {
        self.source.as_deref()?.tab(self.selected)
    }

    /// Remembers the tab to be on once a tab saved from the list has closed.
    pub(crate) fn return_after_close(&mut self, tab: TabId) {
        self.choosing.back = Some(tab);
    }

    pub(crate) fn take_return_tab(&mut self) -> Option<TabId> {
        self.choosing.back.take()
    }

    /// Shows the picker over the open tabs, the one used last first.
    pub(crate) fn open_tabs(&mut self, tabs: Vec<OpenTab>) {
        self.worker.cancel_grep();
        self.show(
            TABS_COMMAND,
            OpenSource::new(tabs, &self.root, self.have_nerd_font),
        );
        self.refilter();
    }

    /// Lists `tabs` instead, keeping the text typed, the mode and the row.
    /// Does nothing unless the open tabs are listed.
    pub(crate) fn refresh_open_tabs(&mut self, tabs: Vec<OpenTab>) {
        if self.source_as::<OpenSource>().is_none() {
            return;
        }
        let (selected, scroll) = (self.selected, self.scroll.get());
        self.source = Some(Box::new(OpenSource::new(
            tabs,
            &self.root,
            self.have_nerd_font,
        )));
        self.choosing.menu = None;
        self.refilter();
        // A search whose matches are all gone would leave an empty list.
        if self.len() == 0 {
            self.query.clear();
            self.refilter();
        }
        self.selected = selected.min(self.len().saturating_sub(1));
        self.scroll.set(scroll);
    }
}

/// The open tabs, the one used last first.
pub(crate) struct OpenSource {
    /// Each tab and how it is shown.
    tabs: Vec<(OpenTab, String)>,
    ranker: Ranker,
    have_nerd_font: bool,
    /// Indices into `tabs`, best match first.
    hits: Vec<usize>,
}

impl OpenSource {
    pub(crate) fn new(tabs: Vec<OpenTab>, root: &Path, have_nerd_font: bool) -> Self {
        let tabs = tabs
            .into_iter()
            .map(|tab| {
                let shown = tab
                    .file
                    .as_deref()
                    .map_or_else(|| tab.label.clone(), |file| shown_path(file, root));
                (tab, shown)
            })
            .collect();
        Self {
            tabs,
            ranker: Ranker::new(),
            have_nerd_font,
            hits: Vec::new(),
        }
    }

    fn entry(&self, index: usize) -> Option<&(OpenTab, String)> {
        self.tabs.get(*self.hits.get(index)?)
    }
}

impl PickerSource for OpenSource {
    fn title(&self) -> &'static str {
        "Open tabs"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.tabs.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        DisplayState::Ready
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        OPEN_KEYS
    }

    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(i32, usize)> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, (_, shown))| ranker.score(shown, query).map(|score| (score, i)))
            .collect();
        // Ties keep their order: the tab used last comes first.
        scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::new();
        self.hits
            .iter()
            .skip(range.start)
            .take(range.len())
            .filter_map(|&i| self.tabs.get(i))
            .map(|(tab, shown)| {
                // Only a file has a file icon.
                let icon = self.have_nerd_font && tab.file.is_some();
                let mut spans = path_spans(shown, query, &mut ranker, icon);
                if tab.unsaved {
                    spans.push(Span::new(" ●", Role::Text));
                }
                Row {
                    spans,
                    ..Row::default()
                }
            })
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        self.entry(index)
            .map(|(tab, _)| HostRequest::GoToTab(tab.id))
    }

    fn opens_choosing(&self) -> bool {
        true
    }

    fn tab(&self, index: usize) -> Option<TabId> {
        self.entry(index).map(|(tab, _)| tab.id)
    }

    fn previews(&self) -> bool {
        true
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        let path = self.entry(index)?.0.file.clone()?;
        Some(Subject::File { path, row: None })
    }

    fn reveal(&self, index: usize) -> Option<HostRequest> {
        self.entry(index)?
            .0
            .file
            .clone()
            .map(HostRequest::RevealInTree)
    }
}

#[cfg(test)]
#[path = "picker_open_tests.rs"]
mod tests;
