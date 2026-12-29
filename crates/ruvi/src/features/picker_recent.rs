//! The recently used files (`<leader>s.`), after snacks.nvim's `recent`.

use std::ops::Range;
use std::path::{Path, PathBuf};

use super::files::path_spans;
use super::source::{DisplayState, PickerSource, Row, count_of};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;
use ruvi_tui::ui::KeyHint;

const RECENT_KEYS: &[KeyHint] = &[
    ("Enter", "open"),
    ("Ctrl-n/p", "move"),
    ("Ctrl-t", "tree"),
    ("Esc", "close"),
];

/// How `path` reads in a list: from the project's root when it is inside it.
pub(super) fn shown_path(path: &Path, root: &Path) -> String {
    let within = |root: &Path| path.strip_prefix(root).ok().map(Path::to_path_buf);
    within(root)
        // Recorded paths are canonical, and the root may not be.
        .or_else(|| root.canonicalize().ok().and_then(|root| within(&root)))
        .unwrap_or_else(|| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// Files used lately, the latest first.
pub(crate) struct RecentSource {
    /// Each file and how it is shown.
    files: Vec<(PathBuf, String)>,
    ranker: Ranker,
    have_nerd_font: bool,
    /// Indices into `files`, best match first.
    hits: Vec<usize>,
}

impl RecentSource {
    pub(crate) fn new(files: Vec<PathBuf>, root: &Path, have_nerd_font: bool) -> Self {
        let files = files
            .into_iter()
            .map(|path| {
                let shown = shown_path(&path, root);
                (path, shown)
            })
            .collect();
        Self {
            files,
            ranker: Ranker::new(),
            have_nerd_font,
            hits: Vec::new(),
        }
    }

    fn path(&self, index: usize) -> Option<PathBuf> {
        let (path, _) = self.files.get(*self.hits.get(index)?)?;
        Some(path.clone())
    }
}

impl PickerSource for RecentSource {
    fn title(&self) -> &'static str {
        "Recent files"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.files.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        if self.files.is_empty() && query.is_empty() {
            DisplayState::Empty("No recent files")
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        RECENT_KEYS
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
            .map(|(_, shown)| Row {
                spans: path_spans(shown, query, &mut ranker, self.have_nerd_font),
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

#[cfg(test)]
#[path = "picker_recent_tests.rs"]
mod tests;
