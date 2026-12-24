//! The picker over the project's files.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use super::source::{PickerSource, Role, Row, Span};
use crate::file_index::{FileIndex, Ranker};
use crate::plugin::HostRequest;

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
        Self {
            index,
            scanning,
            ranker: Ranker::new(),
            have_nerd_font,
            hits: Vec::new(),
        }
    }

    /// Installs a completed background scan and re-filters against `query`.
    pub(crate) fn set_index(&mut self, index: Arc<FileIndex>, query: &str) {
        self.index = Some(index);
        self.scanning = false;
        self.filter(query);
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

    fn row<'a>(&self, file: &'a str, query: &str, ranker: &mut Ranker) -> Row<'a> {
        let name_start = file.rfind('/').map_or(0, |i| i + 1);
        let mut spans = Vec::new();
        if self.have_nerd_font {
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
        Row {
            spans,
            ..Row::default()
        }
    }
}

impl PickerSource for FilesSource {
    fn title(&self) -> &'static str {
        if self.index.as_deref().is_some_and(FileIndex::is_truncated) {
            " Files (first 100000) "
        } else {
            " Files "
        }
    }

    fn count(&self) -> String {
        match (self.index.as_deref(), self.scanning) {
            (None, true) => "scanning...".to_owned(),
            (None, false) => "0/0".to_owned(),
            (Some(index), true) => format!("{}/{} scanning...", self.hits.len(), index.len()),
            (Some(index), false) => format!("{}/{}", self.hits.len(), index.len()),
        }
    }

    fn len(&self) -> usize {
        self.hits.len()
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
            .map(|file| self.row(file, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        self.path(index).map(HostRequest::OpenFile)
    }

    fn reveal(&self, index: usize) -> Option<PathBuf> {
        self.path(index)
    }
}
