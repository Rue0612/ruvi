//! The picker's live text search over the project.

use std::ops::Range;
use std::path::{Path, PathBuf};

use super::source::{PickerSource, Role, Row, Span};
use crate::file_index::FileIndex;
use crate::grep::{self, GrepHit, GrepResults, Needle};
use crate::plugin::HostRequest;

/// The lines of the project's files that contain the query.
pub(crate) struct GrepSource {
    index: FileIndex,
    have_nerd_font: bool,
    needle: Option<Needle>,
    results: GrepResults,
}

impl GrepSource {
    /// Scans the project at `root`; nothing is searched until [`Self::filter`].
    pub(crate) fn new(root: &Path, have_nerd_font: bool) -> Self {
        Self {
            index: FileIndex::scan(root, false),
            have_nerd_font,
            needle: None,
            results: GrepResults::default(),
        }
    }

    /// Matching lines as `(path, 1-based line)`, in order.
    pub(crate) fn lines(&self) -> Vec<(&str, usize)> {
        self.results
            .hits
            .iter()
            .filter_map(|h| self.index.file(h.file).map(|f| (f, h.row + 1)))
            .collect()
    }

    fn row<'a>(&'a self, hit: &'a GrepHit) -> Row<'a> {
        let Some(file) = self.index.file(hit.file) else {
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
        if self.index.is_truncated() {
            " Grep (first 100000 files) "
        } else {
            " Grep "
        }
    }

    fn count(&self) -> String {
        let more = if self.results.truncated { "+" } else { "" };
        format!("{}{more}", self.results.hits.len())
    }

    fn len(&self) -> usize {
        self.results.hits.len()
    }

    fn filter(&mut self, query: &str) {
        let Some(needle) = Needle::new(query) else {
            self.needle = None;
            self.results = GrepResults::default();
            return;
        };
        // A longer query can only match where the shorter one did, unless that
        // search was cut short.
        let narrow = self
            .needle
            .as_ref()
            .is_some_and(|old| old.narrows_to(&needle) && !self.results.truncated);
        let only = narrow.then(|| self.results.files.clone());
        self.results = grep::search(&self.index, &needle, only.as_deref());
        self.needle = Some(needle);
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
            path: self.index.path(hit.file)?,
            row: hit.row,
            col: hit.col,
        })
    }

    fn reveal(&self, index: usize) -> Option<PathBuf> {
        let hit = self.results.hits.get(index)?;
        self.index.path(hit.file)
    }
}
