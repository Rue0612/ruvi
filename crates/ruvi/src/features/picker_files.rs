//! The picker over the project's files.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use super::Picker;
use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use crate::features::file_preview::Subject;
use crate::file_index::{FileIndex, Ranker};
use crate::plugin::HostRequest;
use ruvi_tui::ui::KeyHint;

const FILES_KEYS: &[KeyHint] = &[
    ("Enter", "open"),
    ("Ctrl-n/p", "move"),
    ("Ctrl-t", "tree"),
    ("Esc", "close"),
];

/// The project's files, fuzzy-ranked.
pub(crate) struct FilesSource {
    index: Option<Arc<FileIndex>>,
    scanning: bool,
    ranker: Ranker,
    have_nerd_font: bool,
    /// Indices into `index`, best match first.
    hits: Vec<usize>,
}

impl FilesSource {
    /// Opens the file picker with an optional cached index and scan status.
    pub(crate) fn new(index: Option<Arc<FileIndex>>, scanning: bool, have_nerd_font: bool) -> Self {
        let mut ranker = Ranker::new();
        let hits = index
            .as_deref()
            .map_or_else(Vec::new, |idx| ranker.rank(idx, ""));
        Self {
            index,
            scanning,
            ranker,
            have_nerd_font,
            hits,
        }
    }

    /// Installs a completed background scan and re-filters against `query`.
    /// Gives the row where the file of row `chosen` is now.
    pub(crate) fn set_index(
        &mut self,
        index: Arc<FileIndex>,
        query: &str,
        chosen: usize,
    ) -> Option<usize> {
        let file = self.visible().get(chosen).map(|&file| file.to_owned());
        self.index = Some(index);
        self.scanning = false;
        self.filter(query);
        let file = file?;
        self.visible().iter().position(|&shown| shown == file)
    }

    /// Relative paths of the current matches, best first.
    pub(crate) fn visible(&self) -> Vec<&str> {
        let Some(index) = self.index.as_deref() else {
            return Vec::new();
        };
        self.hits.iter().filter_map(|&i| index.file(i)).collect()
    }

    fn path(&self, index: usize) -> Option<PathBuf> {
        let file_index = self.index.as_deref()?;
        self.hits.get(index).and_then(|&i| file_index.path(i))
    }
}

/// A file's icon and its path: the directories muted, what `query` matched
/// highlighted.
pub(super) fn path_spans<'a>(
    file: &'a str,
    query: &str,
    ranker: &mut Ranker,
    have_nerd_font: bool,
) -> Vec<Span<'a>> {
    let name_start = file.rfind('/').map_or(0, |i| i + 1);
    let mut spans = Vec::new();
    if have_nerd_font {
        spans.push(Span::file_icon(&file[name_start..]));
    }
    let matched = ranker.match_positions(file, query);
    for (char_idx, (byte, ch)) in file.char_indices().enumerate() {
        let role = match (matched.binary_search(&char_idx).is_ok(), byte >= name_start) {
            (true, _) => Role::Match,
            (false, true) => Role::Text,
            (false, false) => Role::Muted,
        };
        spans.push(Span::new(&file[byte..byte + ch.len_utf8()], role));
    }
    spans
}

impl PickerSource for FilesSource {
    fn title(&self) -> &'static str {
        if self.index.as_deref().is_some_and(FileIndex::is_truncated) {
            "Files (first 100000)"
        } else {
            "Files"
        }
    }

    fn count(&self) -> String {
        match (self.index.as_deref(), self.scanning) {
            (None, true) => "scanning...".to_owned(),
            (None, false) => "0".to_owned(),
            (Some(index), true) => {
                format!("{} scanning...", count_of(self.hits.len(), index.len()))
            }
            (Some(index), false) => count_of(self.hits.len(), index.len()),
        }
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        let Some(index) = self.index.as_deref() else {
            return DisplayState::Indexing;
        };
        if index.is_empty() && query.is_empty() {
            DisplayState::Empty("No files found")
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        FILES_KEYS
    }

    fn filter(&mut self, query: &str) {
        if let Some(index) = self.index.as_deref() {
            self.hits = self.ranker.rank(index, query);
        } else {
            self.hits.clear();
        }
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        let Some(index) = self.index.as_deref() else {
            return Vec::new();
        };
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::new();
        self.hits
            .iter()
            .skip(range.start)
            .take(range.len())
            .filter_map(|&i| index.file(i))
            .map(|file| Row {
                spans: path_spans(file, query, &mut ranker, self.have_nerd_font),
                ..Row::default()
            })
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        self.path(index).map(HostRequest::OpenFile)
    }

    fn previews(&self) -> bool {
        true
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        let path = self.path(index)?;
        Some(Subject::File { path, row: None })
    }

    fn reveal(&self, index: usize) -> Option<HostRequest> {
        self.path(index).map(HostRequest::RevealInTree)
    }
}

impl Picker {
    /// Relative paths of the current matches, best first.
    #[must_use]
    pub fn visible_files(&self) -> Vec<&str> {
        self.source_as::<FilesSource>()
            .map(FilesSource::visible)
            .unwrap_or_default()
    }
}
