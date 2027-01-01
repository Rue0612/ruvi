//! The files that differ from the last commit (`<leader>gf`), after
//! snacks.nvim's `git_status`.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use ruvi_core::git_signs::{FileState, Untold, changed_files};
use ruvi_tui::ui::{KeyHint, file_state_letter};

use super::files::path_spans;
use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use super::{CHANGES_COMMAND, Picker};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

const CHANGES_KEYS: &[KeyHint] = &[
    ("Enter", "open"),
    ("Ctrl-n/p", "move"),
    ("Ctrl-t", "tree"),
    ("Esc", "close"),
];
const NO_CHANGES: &str = "No changes since the last commit";
const NO_REPOSITORY: &str = "Not in a Git repository";
const FAILED: &str = "Git couldn't tell what changed";

type Told = Result<BTreeMap<PathBuf, FileState>, Untold>;

impl Picker {
    /// Shows the picker over the changed files, which a thread asks Git for.
    pub(crate) fn open_changes(&mut self) {
        self.worker.cancel_grep();
        let source = ChangesSource::new(self.root.clone(), self.have_nerd_font, self.worker.wake());
        self.show(CHANGES_COMMAND, source);
    }

    /// Takes the changed files once Git told them. Returns whether it did.
    pub(super) fn take_changes(&mut self) -> bool {
        let query = self.query.clone();
        let Some(source) = self.source_as_mut::<ChangesSource>() else {
            return false;
        };
        let took = source.take(&query);
        if took {
            self.select_first();
        }
        took
    }
}

/// The changed files, by their path.
pub(crate) struct ChangesSource {
    root: PathBuf,
    /// Gives the files once; `None` after that.
    coming: Option<Receiver<Told>>,
    /// Tells the thread that the list closed.
    closed: Arc<AtomicBool>,
    files: Vec<(String, FileState)>,
    /// Why there are no files.
    nothing: &'static str,
    ranker: Ranker,
    have_nerd_font: bool,
    /// Indices into `files`, best match first.
    hits: Vec<usize>,
}

impl ChangesSource {
    fn new(root: PathBuf, have_nerd_font: bool, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let closed = Arc::new(AtomicBool::new(false));
        let (tell, coming) = mpsc::channel();
        let (folder, stop) = (root.clone(), Arc::clone(&closed));
        // Nobody waits for the thread to end. When it can't start, `tell` is
        // dropped with it, and the list says that Git failed.
        let _ = thread::Builder::new()
            .name("ruvi-picker-git".to_owned())
            .spawn(move || {
                let told = changed_files(&folder, || stop.load(Ordering::Acquire));
                if tell.send(told).is_ok() {
                    wake();
                }
            });
        Self {
            root,
            coming: Some(coming),
            closed,
            files: Vec::new(),
            nothing: NO_CHANGES,
            ranker: Ranker::new(),
            have_nerd_font,
            hits: Vec::new(),
        }
    }
    /// Takes the files when they came. Returns whether anything changed.
    fn take(&mut self, query: &str) -> bool {
        let told = match self.coming.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return false,
            Some(Err(TryRecvError::Disconnected)) => Err(Untold::Failed),
            Some(Ok(told)) => told,
        };
        self.coming = None;
        match told {
            Ok(files) => {
                let named = |path: PathBuf| path.to_string_lossy().into_owned();
                self.files = files.into_iter().map(|(p, s)| (named(p), s)).collect();
            }
            Err(Untold::NoRepository) => self.nothing = NO_REPOSITORY,
            Err(Untold::Failed | Untold::Cancelled) => self.nothing = FAILED,
        }
        self.filter(query);
        true
    }

    fn entry(&self, index: usize) -> Option<&(String, FileState)> {
        self.files.get(*self.hits.get(index)?)
    }

    /// The file of the match at `index`, unless it is deleted.
    fn path(&self, index: usize) -> Option<PathBuf> {
        let (name, state) = self.entry(index)?;
        (*state != FileState::Deleted).then(|| self.root.join(name))
    }
}

impl Drop for ChangesSource {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

impl PickerSource for ChangesSource {
    fn title(&self) -> &'static str {
        "Changed files"
    }

    fn count(&self) -> String {
        if self.coming.is_some() {
            return "searching...".to_owned();
        }
        count_of(self.hits.len(), self.files.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        if self.coming.is_some() {
            DisplayState::Searching
        } else if self.files.is_empty() {
            DisplayState::Empty(self.nothing)
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        CHANGES_KEYS
    }

    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let scored = self.files.iter().enumerate();
        let mut scored: Vec<(i32, usize)> = scored
            .filter_map(|(i, (name, _))| ranker.score(name, query).map(|score| (score, i)))
            .collect();
        // Ties keep the order of the paths.
        scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::new();
        range
            .map_while(|index| self.entry(index))
            .map(|(name, state)| Row {
                spans: path_spans(name, query, &mut ranker, self.have_nerd_font),
                right: Some(Span::new(file_state_letter(*state), Role::Change(*state))),
                ..Row::default()
            })
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let (name, _) = self.entry(index)?;
        let deleted = || HostRequest::Message(format!("{name} is deleted"));
        Some(self.path(index).map_or_else(deleted, HostRequest::OpenFile))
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
#[path = "picker_changes_tests.rs"]
mod tests;
