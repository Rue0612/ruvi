//! The open files (`<leader><leader>`), after snacks.nvim's `buffers`.

use std::ops::Range;
use std::path::{Path, PathBuf};

use ruvi_core::editor::BufferId;

use super::Picker;
use super::files::path_spans;
use super::recent::shown_path;
use super::source::{DisplayState, PickerSource, Role, Row, Span};
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

const OPEN_FOOTER: &str = "Enter go · Ctrl-x close · Ctrl-n/p move · Ctrl-t tree · Esc leave";
/// What a file without a name is called, as on the tabline.
const NO_NAME: &str = "[No Name]";

/// One open file, as the host reports it.
pub(crate) struct OpenEntry {
    pub(crate) id: BufferId,
    pub(crate) path: Option<PathBuf>,
    pub(crate) unsaved: bool,
}

impl Picker {
    /// Shows the picker over the open files, the one used last first.
    pub(crate) fn open_files(&mut self, entries: Vec<OpenEntry>) {
        self.worker.cancel_grep();
        self.show(OpenSource::new(entries, &self.root, self.have_nerd_font));
        self.refilter();
    }

    /// Lists `entries` instead, keeping the text typed and the row. Does
    /// nothing unless the open files are listed.
    pub(crate) fn refresh_open_files(&mut self, entries: Vec<OpenEntry>) {
        if self.source_as::<OpenSource>().is_none() {
            return;
        }
        let (selected, scroll) = (self.selected, self.scroll.get());
        self.source = Some(Box::new(OpenSource::new(
            entries,
            &self.root,
            self.have_nerd_font,
        )));
        self.refilter();
        self.selected = selected.min(self.len().saturating_sub(1));
        self.scroll.set(scroll);
    }
}

/// The open files, the one used last first.
pub(crate) struct OpenSource {
    /// Each file and how it is shown.
    files: Vec<(OpenEntry, String)>,
    ranker: Ranker,
    have_nerd_font: bool,
    /// Indices into `files`, best match first.
    hits: Vec<usize>,
}

impl OpenSource {
    pub(crate) fn new(entries: Vec<OpenEntry>, root: &Path, have_nerd_font: bool) -> Self {
        let files = entries
            .into_iter()
            .map(|entry| {
                let shown = entry
                    .path
                    .as_deref()
                    .map_or_else(|| NO_NAME.to_owned(), |path| shown_path(path, root));
                (entry, shown)
            })
            .collect();
        Self {
            files,
            ranker: Ranker::new(),
            have_nerd_font,
            hits: Vec::new(),
        }
    }

    fn entry(&self, index: usize) -> Option<&OpenEntry> {
        let (entry, _) = self.files.get(*self.hits.get(index)?)?;
        Some(entry)
    }
}

impl PickerSource for OpenSource {
    fn title(&self) -> &'static str {
        " Open Files "
    }

    fn count(&self) -> String {
        format!("{}/{}", self.hits.len(), self.files.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        if self.files.is_empty() && query.is_empty() {
            DisplayState::Empty("No open files")
        } else {
            DisplayState::Ready
        }
    }

    fn footer(&self) -> &'static str {
        OPEN_FOOTER
    }

    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(i32, usize)> = self
            .files
            .iter()
            .enumerate()
            .filter_map(|(i, (_, shown))| ranker.score(shown, query).map(|score| (score, i)))
            .collect();
        // Ties keep their order: the file used last comes first.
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
            .filter_map(|&i| self.files.get(i))
            .map(|(entry, shown)| {
                let mut spans = path_spans(shown, query, &mut ranker, self.have_nerd_font);
                if entry.unsaved {
                    spans.push(Span::new(" +", Role::Text));
                }
                Row {
                    spans,
                    ..Row::default()
                }
            })
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        self.entry(index).map(|file| HostRequest::GoToFile(file.id))
    }

    fn close_item(&self, index: usize) -> Option<HostRequest> {
        self.entry(index)
            .map(|file| HostRequest::CloseFile(file.id))
    }

    fn reveal(&self, index: usize) -> Option<PathBuf> {
        self.entry(index)?.path.clone()
    }
}

#[cfg(test)]
#[path = "picker_open_tests.rs"]
mod tests;
