//! The thread that reads the index, compares buffers with it and stages
//! changes, so that typing never waits for `git` or for a diff. It sleeps
//! until a buffer changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;

use super::status::{GitStatus, TreeStatus};
use super::{GitMarks, GitPick};
use crate::editor::{BufferId, EditorState};
use crate::tx::BufferVersion;

mod thread;

use thread::{Done, Job, start};

/// Wakes the event loop when marks are ready.
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Which earlier text of a file a diff compares with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffBase {
    /// The staged text.
    Index,
    /// The text of the last commit.
    Head,
}

struct Thread {
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

/// Keeps [`EditorState`]'s Git marks up to date.
pub struct GitSignsWorker {
    wake: Wake,
    /// Started by the first file, dropped when the signs are turned off.
    thread: Option<Thread>,
    /// The version and file of each buffer last sent.
    sent: HashMap<BufferId, (BufferVersion, PathBuf)>,
    /// Buffers whose indexed text may have changed.
    stale: HashSet<BufferId>,
    /// What the last command did, until it is shown.
    message: Option<String>,
    /// Whether the user turned the blame of the line over from its setting.
    line_blame_toggled: bool,
    /// Whether the marks were last asked to carry the blame.
    line_blame: bool,
    /// What the file tree shows.
    tree: TreeStatus,
}

/// Told when a buffer is not a file `git` could have.
const NO_FILE: &str = "No Git signs in this buffer";
/// Told for a file whose bytes the buffer doesn't hold.
const NOT_UTF8: &str = "This file is not UTF-8: stage it with git add";

impl GitSignsWorker {
    /// A worker that calls `wake` when there are new marks to apply.
    #[must_use]
    pub fn new(wake: Wake) -> Self {
        Self {
            wake,
            thread: None,
            sent: HashMap::new(),
            stale: HashSet::new(),
            message: None,
            line_blame_toggled: false,
            line_blame: false,
            tree: TreeStatus::default(),
        }
    }

    /// What a finished command has to tell.
    pub fn take_message(&mut self) -> Option<String> {
        self.message.take()
    }

    /// Stages what `pick` chooses of the active buffer, as it is on screen,
    /// saved or not. Returns why it can't; the thread tells the rest.
    pub fn stage(&self, editor: &EditorState, pick: GitPick) -> Option<String> {
        let buffer = editor.active_buffer_id();
        let buf = editor.active_buffer();
        let job = |path| Job::Stage {
            buffer,
            path,
            text: buf.rope().clone(),
            ending: buf.line_ending(),
            pick,
        };
        if buf.encoding_lossy() {
            return Some(NOT_UTF8.to_owned());
        }
        self.command(buffer, job)
    }

    /// Takes back the last [`Self::stage`] of the active buffer. Returns why
    /// it can't; the thread tells the rest.
    pub fn undo_stage(&self, editor: &EditorState) -> Option<String> {
        let buffer = editor.active_buffer_id();
        let text = editor.active_buffer().rope().clone();
        self.command(buffer, |path| Job::UndoStage { buffer, path, text })
    }

    /// Shows who last changed the line under the cursor in a float. Returns
    /// why it can't.
    pub fn blame_line(&self, editor: &EditorState) -> Option<String> {
        let buffer = editor.active_buffer_id();
        let row = editor.cursor_row_byte_col().0.0;
        let text = editor.active_buffer().rope().clone();
        self.command(buffer, |path| Job::Blame {
            buffer,
            path,
            text,
            row,
        })
    }

    /// Opens the diff of the active buffer against `base`. Returns why it
    /// can't.
    pub fn diff(&self, editor: &EditorState, base: DiffBase) -> Option<String> {
        let buffer = editor.active_buffer_id();
        self.command(buffer, |path| Job::Diff { buffer, path, base })
    }

    /// Turns the blame at the end of the cursor's line on or off. Returns the
    /// message to show.
    pub fn toggle_line_blame(&mut self) -> String {
        self.line_blame_toggled = !self.line_blame_toggled;
        let state = if self.line_blame { "off" } else { "on" };
        format!("Line blame {state}")
    }

    /// Sends the job of a command on `buffer`.
    fn command(&self, buffer: BufferId, job: impl FnOnce(PathBuf) -> Job) -> Option<String> {
        let known = self.thread.as_ref().zip(self.sent.get(&buffer));
        let sent = known.is_some_and(|(thread, (_, path))| {
            let job = job(path.clone());
            thread.jobs.send(job).is_ok()
        });
        (!sent).then(|| NO_FILE.to_owned())
    }

    /// The index may have changed (a commit, a `git add`): read it again.
    pub fn refresh_all(&mut self) {
        self.stale.extend(self.sent.keys().copied());
        self.tree.forget();
    }

    /// The files under `root` that differ from Git, for the file tree. They
    /// are read again when `root` or `listing` changes, after a save and when
    /// the index may have changed.
    pub fn tree_status(&mut self, root: &Path, listing: u64) -> Arc<GitStatus> {
        self.tree.of(root, listing, &self.wake)
    }

    /// `buffer` was saved: its file may be new to Git, or ignored by it.
    pub fn refresh(&mut self, buffer: BufferId) {
        self.stale.insert(buffer);
        self.tree.forget();
    }

    /// Applies the marks that are ready and sends the buffers that changed.
    /// With `enabled` off, removes every mark. `line_blame` is the setting of
    /// the blame at the end of the line. Returns `true` when the screen needs
    /// a redraw.
    pub fn sync(&mut self, editor: &mut EditorState, enabled: bool, line_blame: bool) -> bool {
        if !enabled {
            self.thread = None;
            self.sent.clear();
            self.stale.clear();
            let closed = editor.close_git_diff();
            return editor.clear_git_marks() | closed;
        }
        let line_blame = line_blame != self.line_blame_toggled;
        if line_blame != self.line_blame {
            self.line_blame = line_blame;
            self.stale.extend(self.sent.keys().copied());
        }
        let mut redraw = editor.tidy_git_diff();
        redraw |= self.apply(editor);
        redraw |= self.send(editor);
        redraw
    }

    fn apply(&mut self, editor: &mut EditorState) -> bool {
        let Some(thread) = &self.thread else {
            return false;
        };
        let mut redraw = false;
        while let Ok(done) = thread.done.try_recv() {
            match done {
                Done::Marks {
                    buffer,
                    path,
                    marks,
                } => {
                    let current = self.sent.get(&buffer);
                    if current.is_some_and(|(_, sent)| *sent == path) {
                        redraw |= editor.set_git_marks(buffer, marks);
                    }
                }
                Done::Message(message) => {
                    self.message = Some(message);
                    redraw = true;
                }
                // Too late once the user has moved on.
                Done::Blame { buffer, row, told }
                    if buffer == editor.active_buffer_id()
                        && row == editor.cursor_row_byte_col().0.0 =>
                {
                    editor.open_blame_float(told.as_ref());
                    redraw = true;
                }
                Done::View { buffer, base, text } if buffer == editor.active_buffer_id() => {
                    editor.open_git_diff(base, &text);
                    redraw = true;
                }
                Done::Blame { .. } | Done::View { .. } => {}
            }
        }
        redraw
    }

    fn send(&mut self, editor: &mut EditorState) -> bool {
        let mut redraw = false;
        let mut open = HashSet::new();
        for id in editor.buffer_ids().collect::<Vec<_>>() {
            let Some(buf) = editor.buffer(id) else {
                continue;
            };
            let unfit = editor.is_view_buffer(id)
                || buf.binary_guard()
                || buf.large_file_guard()
                || buf.truncated();
            let Some(path) = buf.path().filter(|_| !unfit) else {
                continue;
            };
            open.insert(id);
            let sent = self.sent.get(&id);
            let moved = sent.is_none_or(|(_, old)| old != path);
            let reload = self.stale.remove(&id) || moved;
            if !reload && sent.is_some_and(|(version, _)| *version == buf.version()) {
                continue;
            }
            let job = Job::Compare {
                buffer: id,
                path: path.clone(),
                text: buf.rope().clone(),
                reload,
                blame: self.line_blame,
            };
            self.sent.insert(id, (buf.version(), path.clone()));
            let thread = self.thread.get_or_insert_with(|| start(self.wake.clone()));
            let _ = thread.jobs.send(job);
        }
        let closed: Vec<BufferId> = self
            .sent
            .keys()
            .filter(|id| !open.contains(id))
            .copied()
            .collect();
        for id in closed {
            self.sent.remove(&id);
            if let Some(thread) = &self.thread {
                let _ = thread.jobs.send(Job::Forget(id));
            }
            redraw |= editor.set_git_marks(id, GitMarks::default());
        }
        redraw
    }
}
