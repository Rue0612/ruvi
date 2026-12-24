//! The picker's live text search over the project.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use super::source::{DisplayState, PickerSource, Role, Row, Span};
use crate::file_index::FileIndex;
use crate::grep::{GrepHit, GrepResults, Needle};
use crate::plugin::HostRequest;

const GREP_FOOTER: &str = "Enter open · Ctrl-n/p move · Ctrl-t tree · Ctrl-u/w clear · Esc close";

/// What the picker worker should do after a grep query change.
pub(crate) enum GrepDispatch {
    /// Query is empty: cancel any in-flight grep.
    Clear,
    /// Index is still scanning: wait for it to finish before grepping.
    WaitForIndex,
    /// Run a background grep search on `index`.
    Search {
        index: Arc<FileIndex>,
        needle: Needle,
        only: Option<Vec<usize>>,
    },
}

/// The lines of the project's files that contain the query.
pub(crate) struct GrepSource {
    index: Option<Arc<FileIndex>>,
    have_nerd_font: bool,
    needle: Option<Needle>,
    results: GrepResults,
    /// Last completed non-truncated search, used to narrow longer queries.
    narrow_cache: Option<(Needle, Vec<usize>)>,
    searching: bool,
}

impl GrepSource {
    /// Creates a grep source waiting for a background [`FileIndex::scan`].
    pub(crate) fn new_pending(have_nerd_font: bool) -> Self {
        Self {
            index: None,
            have_nerd_font,
            needle: None,
            results: GrepResults::default(),
            narrow_cache: None,
            searching: false,
        }
    }

    /// Installs the scanned index.
    pub(crate) fn set_index(&mut self, index: Arc<FileIndex>) {
        self.index = Some(index);
    }

    /// Prepares a background grep search for `query`.
    pub(crate) fn prepare_search(&mut self, query: &str) -> GrepDispatch {
        let Some(needle) = Needle::new(query) else {
            self.needle = None;
            self.results = GrepResults::default();
            self.narrow_cache = None;
            self.searching = false;
            return GrepDispatch::Clear;
        };
        let Some(index) = self.index.as_ref().map(Arc::clone) else {
            self.needle = None;
            self.results = GrepResults::default();
            self.searching = true;
            return GrepDispatch::WaitForIndex;
        };
        // A longer query can only match where the shorter one did, unless that
        // search was cut short.
        let only = self
            .narrow_cache
            .as_ref()
            .filter(|(old, _)| old.narrows_to(&needle))
            .map(|(_, files)| files.clone());
        self.results = GrepResults::default();
        self.needle = None;
        self.searching = true;
        GrepDispatch::Search {
            index,
            needle,
            only,
        }
    }

    /// Installs completed background search results.
    pub(crate) fn set_results(&mut self, needle: Needle, results: GrepResults) {
        self.narrow_cache = if results.truncated {
            None
        } else {
            Some((needle.clone(), results.files.clone()))
        };
        self.needle = Some(needle);
        self.results = results;
        self.searching = false;
    }

    /// Matching lines as `(path, 1-based line)`, in order.
    pub(crate) fn lines(&self) -> Vec<(String, usize)> {
        let Some(index) = self.index.as_deref() else {
            return Vec::new();
        };
        self.results
            .hits
            .iter()
            .filter_map(|h| index.file(h.file).map(|f| (f.to_owned(), h.row + 1)))
            .collect()
    }

    fn row<'a>(&'a self, hit: &'a GrepHit) -> Row<'a> {
        let Some(file) = self.index.as_deref().and_then(|idx| idx.file(hit.file)) else {
            return Row::default();
        };
        let mut spans = Vec::new();
        if self.have_nerd_font {
            let name = file.rsplit('/').next().unwrap_or(file);
            spans.push(Span::file_icon(name));
        }
        spans.push(Span::new(file, Role::Text));
        spans.push(Span::new(format!(":{}  ", hit.row + 1), Role::Muted));
        self.push_line(hit, &mut spans);
        Row {
            spans,
            ..Row::default()
        }
    }

    /// The matching line, with what matched set apart.
    fn push_line<'a>(&self, hit: &'a GrepHit, spans: &mut Vec<Span<'a>>) {
        let len = self.needle.as_ref().map_or(0, Needle::len);
        match hit.match_start {
            Some(start) if len > 0 && start + len <= hit.text.len() => {
                spans.push(Span::new(&hit.text[..start], Role::Text));
                spans.push(Span::new(&hit.text[start..start + len], Role::Match));
                spans.push(Span::new(&hit.text[start + len..], Role::Text));
            }
            _ => spans.push(Span::new(hit.text.as_str(), Role::Text)),
        }
    }
}

impl PickerSource for GrepSource {
    fn title(&self) -> &'static str {
        if self.index.as_deref().is_some_and(FileIndex::is_truncated) {
            " Grep (first 100000 files) "
        } else {
            " Grep "
        }
    }

    fn count(&self) -> String {
        if self.index.is_none() || self.searching || self.needle.is_none() {
            return String::new();
        }
        let more = if self.results.truncated { "+" } else { "" };
        format!("{}{more}", self.results.hits.len())
    }

    fn len(&self) -> usize {
        self.results.hits.len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        if self.index.is_none() {
            DisplayState::Indexing
        } else if query.is_empty() {
            DisplayState::IdlePrompt
        } else if self.searching {
            DisplayState::Searching
        } else {
            DisplayState::Ready
        }
    }

    fn footer(&self) -> &'static str {
        GREP_FOOTER
    }

    fn filter(&mut self, _query: &str) {
        // Grep filtering runs asynchronously via `Picker::refilter` and
        // `GrepSource::prepare_search`.
    }

    fn rows(&self, range: Range<usize>, _query: &str) -> Vec<Row<'_>> {
        self.results
            .hits
            .iter()
            .skip(range.start)
            .take(range.len())
            .map(|hit| self.row(hit))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let hit = self.results.hits.get(index)?;
        Some(HostRequest::OpenFileAt {
            path: self.index.as_deref()?.path(hit.file)?,
            row: hit.row,
            col: hit.col,
        })
    }

    fn reveal(&self, index: usize) -> Option<PathBuf> {
        let hit = self.results.hits.get(index)?;
        self.index.as_deref()?.path(hit.file)
    }
}
