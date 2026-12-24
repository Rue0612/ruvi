//! The picker's live text search over the project.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use super::source::{DisplayState, PickerSource, Role, Row, Span};
use crate::file_index::FileIndex;
use crate::grep::{GrepHit, GrepResults, Needle};
use crate::plugin::HostRequest;

const GREP_FOOTER: &str = "Enter open · Ctrl-n/p move · Ctrl-t tree · Ctrl-u/w clear · Esc close";

/// A background grep search queued by [`GrepSource::filter`].
pub(crate) struct PendingGrep {
    pub(crate) index: Arc<FileIndex>,
    pub(crate) needle: Needle,
    pub(crate) only: Option<Vec<usize>>,
}

/// The lines of the project's files that contain the query.
pub(crate) struct GrepSource {
    index: Option<Arc<FileIndex>>,
    scanning: bool,
    searching: bool,
    have_nerd_font: bool,
    needle: Option<Needle>,
    results_needle: Option<Needle>,
    results: GrepResults,
    /// Last completed non-truncated search, used to narrow longer queries.
    narrow_cache: Option<(Needle, Vec<usize>)>,
    active_gen: u64,
    pending_search: Option<PendingGrep>,
    needs_cancel: bool,
}

impl GrepSource {
    /// Opens live grep with an optional cached index; nothing is searched until [`Self::filter`].
    pub(crate) fn new(index: Option<Arc<FileIndex>>, scanning: bool, have_nerd_font: bool) -> Self {
        Self {
            index,
            scanning,
            searching: false,
            have_nerd_font,
            needle: None,
            results_needle: None,
            results: GrepResults::default(),
            narrow_cache: None,
            active_gen: 0,
            pending_search: None,
            needs_cancel: false,
        }
    }

    /// Installs a completed background scan and queues a grep if a query is typed.
    pub(crate) fn set_index(&mut self, index: Arc<FileIndex>, query: &str) {
        self.index = Some(index);
        self.scanning = false;
        self.results = GrepResults::default();
        self.results_needle = None;
        self.narrow_cache = None;
        self.filter(query);
    }

    /// Takes the next background grep request queued by [`Self::filter`].
    pub(crate) const fn take_pending_search(&mut self) -> Option<PendingGrep> {
        self.pending_search.take()
    }

    /// Returns `true` if an in-flight grep should be cancelled (empty query).
    pub(crate) const fn take_needs_cancel(&mut self) -> bool {
        let cancel = self.needs_cancel;
        self.needs_cancel = false;
        cancel
    }

    /// Records the generation of the latest dispatched grep job.
    pub(crate) const fn set_active_generation(&mut self, generation: u64) {
        self.active_gen = generation;
    }

    /// Applies completed grep results if they match the latest generation.
    pub(crate) fn apply_results(
        &mut self,
        needle: Needle,
        results: GrepResults,
        generation: u64,
    ) -> bool {
        if generation != self.active_gen {
            return false;
        }
        self.narrow_cache = if results.truncated {
            None
        } else {
            Some((needle.clone(), results.files.clone()))
        };
        self.results = results;
        self.results_needle = Some(needle);
        self.searching = false;
        true
    }

    /// Matching lines as `(path, 1-based line)`, in order.
    pub(crate) fn lines(&self) -> Vec<(&str, usize)> {
        let Some(index) = self.index.as_deref() else {
            return Vec::new();
        };
        self.results
            .hits
            .iter()
            .filter_map(|h| index.file(h.file).map(|f| (f, h.row + 1)))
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
        let len = self.results_needle.as_ref().map_or(0, Needle::len);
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
        if self.scanning && self.index.is_none() {
            return "scanning...".to_owned();
        }
        if self.searching {
            return "searching...".to_owned();
        }
        if self.results_needle.is_none() {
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

    fn filter(&mut self, query: &str) {
        let Some(needle) = Needle::new(query) else {
            self.needle = None;
            self.results_needle = None;
            self.results = GrepResults::default();
            self.narrow_cache = None;
            self.searching = false;
            self.pending_search = None;
            self.needs_cancel = true;
            return;
        };
        self.needle = Some(needle.clone());
        let Some(index) = self.index.as_ref() else {
            self.results = GrepResults::default();
            self.results_needle = None;
            self.searching = false;
            self.pending_search = None;
            return;
        };
        // A longer query can only match where the shorter one did, unless that
        // search was cut short.
        let only = self
            .narrow_cache
            .as_ref()
            .filter(|(old, _)| old.narrows_to(&needle))
            .map(|(_, files)| files.clone());
        self.results = GrepResults::default();
        self.results_needle = None;
        self.searching = true;
        self.needs_cancel = false;
        self.pending_search = Some(PendingGrep {
            index: Arc::clone(index),
            needle,
            only,
        });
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
        let file_index = self.index.as_deref()?;
        let hit = self.results.hits.get(index)?;
        Some(HostRequest::OpenFileAt {
            path: file_index.path(hit.file)?,
            row: hit.row,
            col: hit.col,
        })
    }

    fn reveal(&self, index: usize) -> Option<PathBuf> {
        let file_index = self.index.as_deref()?;
        let hit = self.results.hits.get(index)?;
        file_index.path(hit.file)
    }
}
