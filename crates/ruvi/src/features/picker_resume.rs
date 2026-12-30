//! Opening the last search again (`<leader>sr`), after snacks.nvim's `resume`.
//! It is kept in memory only.

use super::Picker;
use super::grep::GrepSource;

/// A search as it was left.
#[derive(Clone, Debug)]
pub(crate) struct LastSearch {
    /// The command that opened it, which lists everything anew.
    pub(crate) command: &'static str,
    /// The word it searched, when it was `<leader>sw`.
    pub(crate) word: Option<String>,
    query: String,
    selected: usize,
}

impl Picker {
    /// The search that closed last.
    pub(crate) fn last_search(&self) -> Option<LastSearch> {
        self.last.clone()
    }

    /// Remembers the open search, which is about to close.
    pub(super) fn remember(&mut self) {
        if self.is_open() {
            let grep = self.source_as::<GrepSource>();
            self.last = Some(LastSearch {
                command: self.command,
                word: grep.and_then(GrepSource::word).map(str::to_owned),
                query: self.query.clone(),
                selected: self.selected,
            });
        }
    }

    /// Goes back to the text and the row of `last`, in the search that just
    /// opened, or once it opens: a language server may have to answer first.
    pub(crate) fn restore(&mut self, last: &LastSearch) {
        if !self.is_open() {
            self.coming_back = Some(last.clone());
            return;
        }
        self.query.clone_from(&last.query);
        self.refilter();
        self.choosing.searching = self.chooses() && !self.query.is_empty();
        self.restoring = Some(last.selected);
        self.select_first();
    }

    /// Forgets the search that waits for its answer.
    pub(crate) fn start_afresh(&mut self) {
        self.coming_back = None;
    }

    /// Selects the first row of new matches, or the one to go back to.
    pub(super) fn select_first(&mut self) {
        let row = self.restoring.unwrap_or(0);
        self.selected = row.min(self.len().saturating_sub(1));
        self.scroll.set(0);
    }
}

#[cfg(test)]
#[path = "picker_resume_tests.rs"]
mod tests;
