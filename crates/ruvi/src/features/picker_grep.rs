//! The picker's live text search over the project (`<leader>sg`) or the open
//! files (`<leader>s/`), after snacks.nvim's `grep` and `grep_buffers`.

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use ruvi_core::editor::EditorState;

use super::recent::shown_path;
use super::source::{DisplayState, PickerSource, Role, Row, Span};
use super::{OPEN_GREP_COMMAND, Picker};
use crate::features::file_preview::Subject;
use crate::file_index::FileIndex;
use crate::grep::{GrepHit, GrepResults, Needle};
use crate::plugin::HostRequest;
use ruvi_tui::ui::KeyHint;

const GREP_KEYS: &[KeyHint] = &[
    ("Enter", "open"),
    ("Ctrl-n/p", "move"),
    ("Ctrl-t", "tree"),
    ("Esc", "close"),
];

/// A background grep search queued by [`GrepSource::filter`].
pub(crate) struct PendingGrep {
    pub(crate) index: Arc<FileIndex>,
    pub(crate) needle: Needle,
    pub(crate) only: Option<Vec<usize>>,
}

/// The last search that finished.
struct Finished {
    /// The files that `results` counts, which a rescan may since have replaced.
    index: Arc<FileIndex>,
    needle: Needle,
    results: GrepResults,
}

/// The lines of the project's files that contain the query.
pub(crate) struct GrepSource {
    index: Option<Arc<FileIndex>>,
    scanning: bool,
    /// A newer search is on its way: what `finished` found is drawn muted and
    /// can't be opened.
    searching: bool,
    have_nerd_font: bool,
    finished: Option<Finished>,
    active_gen: u64,
    pending_search: Option<PendingGrep>,
    needs_cancel: bool,
    /// The word under the cursor, when the search started from it: while the
    /// query is that word, only whole words match.
    word: Option<String>,
}

impl GrepSource {
    /// Opens live grep with an optional cached index; nothing is searched until [`Self::filter`].
    pub(crate) fn new(index: Option<Arc<FileIndex>>, scanning: bool, have_nerd_font: bool) -> Self {
        Self {
            index,
            scanning,
            searching: false,
            have_nerd_font,
            finished: None,
            active_gen: 0,
            pending_search: None,
            needs_cancel: false,
            word: None,
        }
    }

    /// Searches for `word` as a whole word until the query is edited.
    pub(crate) fn of_word(mut self, word: String) -> Self {
        self.word = Some(word);
        self
    }

    /// The word it was opened with.
    pub(crate) fn word(&self) -> Option<&str> {
        self.word.as_deref()
    }

    /// Installs a completed background scan and queues a grep if a query is typed.
    pub(crate) fn set_index(&mut self, index: Arc<FileIndex>, query: &str) {
        self.index = Some(index);
        self.scanning = false;
        self.filter(query);
    }

    /// Whether it searches the open files, not the project.
    pub(crate) fn is_of_open_files(&self) -> bool {
        self.index.as_deref().is_some_and(FileIndex::is_open_files)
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
        let Some(index) = self.index.as_ref() else {
            return false;
        };
        if generation != self.active_gen {
            return false;
        }
        self.finished = Some(Finished {
            index: Arc::clone(index),
            needle,
            results,
        });
        self.searching = false;
        true
    }

    fn hits(&self) -> &[GrepHit] {
        self.finished
            .as_ref()
            .map_or(&[], |f| f.results.hits.as_slice())
    }

    /// The hit at `at` and its files, once no newer search is on its way.
    fn openable(&self, at: usize) -> Option<(&FileIndex, &GrepHit)> {
        let finished = self.finished.as_ref().filter(|_| !self.searching)?;
        Some((&finished.index, finished.results.hits.get(at)?))
    }

    /// Matching lines as `(path, 1-based line)`, in order.
    pub(crate) fn lines(&self) -> Vec<(&str, usize)> {
        let Some(finished) = self.finished.as_ref() else {
            return Vec::new();
        };
        let hits = finished.results.hits.iter();
        hits.filter_map(|h| finished.index.file(h.file).map(|f| (f, h.row + 1)))
            .collect()
    }

    fn row<'a>(&'a self, finished: &'a Finished, hit: &'a GrepHit) -> Row<'a> {
        let Some(file) = finished.index.file(hit.file) else {
            return Row::default();
        };
        let mut spans = Vec::new();
        if self.have_nerd_font {
            let name = file.rsplit('/').next().unwrap_or(file);
            spans.push(Span::file_icon(name));
        }
        spans.push(Span::new(file, Role::Text));
        spans.push(Span::new(format!(":{}  ", hit.row + 1), Role::Muted));
        push_line(hit, finished.needle.len(), &mut spans);
        if self.searching {
            for span in &mut spans {
                span.role = Role::Muted;
            }
        }
        Row {
            spans,
            ..Row::default()
        }
    }
}

/// The matching line, with the `len` bytes that matched set apart.
fn push_line<'a>(hit: &'a GrepHit, len: usize, spans: &mut Vec<Span<'a>>) {
    match hit.match_start {
        Some(start) if len > 0 && start + len <= hit.text.len() => {
            spans.push(Span::new(&hit.text[..start], Role::Text));
            spans.push(Span::new(&hit.text[start..start + len], Role::Match));
            spans.push(Span::new(&hit.text[start + len..], Role::Text));
        }
        _ => spans.push(Span::new(hit.text.as_str(), Role::Text)),
    }
}

impl PickerSource for GrepSource {
    fn title(&self) -> &'static str {
        if self.is_of_open_files() {
            "Grep open files"
        } else if self.index.as_deref().is_some_and(FileIndex::is_truncated) {
            "Grep (first 100000 files)"
        } else {
            "Grep"
        }
    }

    fn count(&self) -> String {
        if self.scanning && self.index.is_none() {
            return "scanning...".to_owned();
        }
        if self.searching {
            return "searching...".to_owned();
        }
        self.finished.as_ref().map_or_else(String::new, |f| {
            let more = if f.results.truncated { "+" } else { "" };
            format!("{}{more}", f.results.hits.len())
        })
    }

    fn len(&self) -> usize {
        self.hits().len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        if self.index.is_none() {
            DisplayState::Indexing
        } else if self.is_of_open_files() && self.index.as_deref().is_some_and(FileIndex::is_empty)
        {
            DisplayState::Empty("No open files")
        } else if query.is_empty() {
            DisplayState::IdlePrompt
        } else if self.searching {
            DisplayState::Searching
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        GREP_KEYS
    }

    fn filter(&mut self, query: &str) {
        let Some(needle) = Needle::new(query) else {
            self.finished = None;
            self.searching = false;
            self.pending_search = None;
            self.needs_cancel = true;
            return;
        };
        let needle = if self.word.as_deref() == Some(query) {
            needle.whole_word()
        } else {
            needle
        };
        let Some(index) = self.index.as_ref() else {
            self.searching = false;
            self.pending_search = None;
            return;
        };
        // A longer query can only match where the shorter one did, unless that
        // search was cut short.
        let only = self
            .finished
            .as_ref()
            .filter(|f| Arc::ptr_eq(&f.index, index))
            .filter(|f| !f.results.truncated && f.needle.narrows_to(&needle))
            .map(|f| f.results.files.clone());
        self.searching = true;
        self.needs_cancel = false;
        self.pending_search = Some(PendingGrep {
            index: Arc::clone(index),
            needle,
            only,
        });
    }

    fn rows(&self, range: Range<usize>, _query: &str) -> Vec<Row<'_>> {
        let Some(finished) = self.finished.as_ref() else {
            return Vec::new();
        };
        let shown = finished.results.hits.iter().skip(range.start);
        shown
            .take(range.len())
            .map(|hit| self.row(finished, hit))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let (files, hit) = self.openable(index)?;
        Some(HostRequest::OpenFileAt {
            path: files.path(hit.file)?,
            row: hit.row,
            col: hit.col,
        })
    }

    fn previews(&self) -> bool {
        true
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        let finished = self.finished.as_ref()?;
        let hit = finished.results.hits.get(index)?;
        let path = finished.index.path(hit.file)?;
        let row = Some(hit.row);
        Some(Subject::File { path, row })
    }

    fn reveal(&self, index: usize) -> Option<HostRequest> {
        let (files, hit) = self.openable(index)?;
        files.path(hit.file).map(HostRequest::RevealInTree)
    }
}

/// The open files with their texts, as `:ls` lists them, the one used last
/// first.
fn open_files(editor: &EditorState, root: &Path) -> FileIndex {
    let windows = editor.recent_windows().iter();
    let used = windows.filter_map(|&id| Some(editor.window(id)?.buffer_id));
    let listed: HashSet<_> = editor.listed_buffer_ids().collect();
    let mut seen = HashSet::new();
    let open = used
        .chain(editor.listed_buffer_ids())
        .filter(|id| listed.contains(id) && seen.insert(*id))
        .filter_map(|id| {
            let buffer = editor.buffer(id)?;
            Some((shown_path(buffer.path()?, root), buffer.rope().clone()))
        });
    FileIndex::of_open(root, open.collect())
}

impl Picker {
    /// Shows live text search over the open files, as they are in the editor.
    pub(crate) fn open_grep_open(&mut self, editor: &EditorState) {
        self.worker.cancel_grep();
        let files = Arc::new(open_files(editor, &self.root));
        self.show(
            OPEN_GREP_COMMAND,
            GrepSource::new(Some(files), false, self.have_nerd_font),
        );
    }

    /// `true` when showing the live text search.
    #[must_use]
    pub fn is_grep(&self) -> bool {
        self.source_as::<GrepSource>().is_some()
    }

    /// Matching lines of the text search as `(path, 1-based line)`, in order.
    #[must_use]
    pub fn grep_lines(&self) -> Vec<(&str, usize)> {
        self.source_as::<GrepSource>()
            .map(GrepSource::lines)
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "picker_grep_tests.rs"]
mod tests;
