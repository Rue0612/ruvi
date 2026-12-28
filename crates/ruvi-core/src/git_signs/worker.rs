//! The thread that reads the index, compares buffers with it and stages
//! changes, so that typing never waits for `git` or for a diff. It sleeps
//! until a buffer changes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use ropey::Rope;

use super::base::{self, Base};
use super::index::{self, Staged};
use super::{GitMarks, GitPick, NO_CHANGE, compare, untracked};
use crate::buffer::LineEnding;
use crate::editor::{BufferId, EditorState};
use crate::tx::BufferVersion;

/// Wakes the event loop when marks are ready.
type Wake = Arc<dyn Fn() + Send + Sync>;

enum Job {
    Compare {
        buffer: BufferId,
        path: PathBuf,
        text: Rope,
        /// Read the index again, not only compare.
        reload: bool,
    },
    Stage {
        buffer: BufferId,
        path: PathBuf,
        text: Rope,
        ending: LineEnding,
        pick: GitPick,
    },
    UndoStage {
        buffer: BufferId,
        path: PathBuf,
        text: Rope,
    },
    Forget(BufferId),
}

enum Done {
    Marks {
        buffer: BufferId,
        path: PathBuf,
        marks: GitMarks,
    },
    /// What a command did, or why it did nothing.
    Message(String),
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
    }

    /// `buffer` was saved: its file may be new to Git, or ignored by it.
    pub fn refresh(&mut self, buffer: BufferId) {
        self.stale.insert(buffer);
    }

    /// Applies the marks that are ready and sends the buffers that changed.
    /// With `enabled` off, removes every mark. Returns `true` when the
    /// screen needs a redraw.
    pub fn sync(&mut self, editor: &mut EditorState, enabled: bool) -> bool {
        if !enabled {
            self.thread = None;
            self.sent.clear();
            self.stale.clear();
            return editor.clear_git_marks();
        }
        let mut redraw = self.apply(editor);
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

fn start(wake: Wake) -> Thread {
    let (jobs, job_rx) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    // Without a thread the jobs go nowhere and no signs show.
    let spawned = std::thread::Builder::new()
        .name("git-signs".to_owned())
        .spawn(move || work(&job_rx, &done_tx, &wake));
    if let Err(error) = spawned {
        tracing::warn!("git signs are off: {error}");
    }
    Thread { jobs, done }
}

/// What the thread knows about a buffer.
struct Known {
    path: PathBuf,
    base: Base,
    marks: GitMarks,
    /// What was staged from it, the last one at the end.
    staged: Vec<Staged>,
}

/// The newest text of each buffer that waits to be compared, and whether to
/// read the index again for it.
type Waiting = BTreeMap<BufferId, (PathBuf, Rope, bool)>;

/// The thread's side of the worker.
struct Work<'a> {
    known: HashMap<BufferId, Known>,
    done: &'a Sender<Done>,
    wake: &'a Wake,
}

impl Work<'_> {
    fn send(&self, done: Done) {
        let _ = self.done.send(done);
        (self.wake)();
    }

    /// Runs a command on `buffer` and tells what it did.
    fn run(&mut self, buffer: BufferId, run: impl FnOnce(&mut Known) -> Result<String, String>) {
        let told = match self.known.get_mut(&buffer) {
            Some(known) => run(known).unwrap_or_else(|why| why),
            None => NO_CHANGE.to_owned(),
        };
        self.send(Done::Message(told));
    }

    /// Compares what waits with the index and sends the marks that changed.
    fn compare_all(&mut self, waiting: &mut Waiting) {
        for (buffer, (path, text, reload)) in std::mem::take(waiting) {
            let old = self.known.remove(&buffer).filter(|k| k.path == path);
            let (base, last, staged) = match old {
                Some(k) if !reload => (k.base, Some(k.marks), k.staged),
                Some(k) => (base::read(&path), Some(k.marks), k.staged),
                None => (base::read(&path), None, Vec::new()),
            };
            let marks = match &base {
                Base::Indexed { text: indexed, .. } => GitMarks {
                    indexed: Some(indexed.clone()),
                    ..compare(indexed, &text.to_string())
                },
                Base::Untracked => untracked(&text.to_string()),
                Base::Nothing => GitMarks::default(),
            };
            if last.as_ref() != Some(&marks) {
                self.send(Done::Marks {
                    buffer,
                    path: path.clone(),
                    marks: marks.clone(),
                });
            }
            let known = Known {
                path,
                base,
                marks,
                staged,
            };
            self.known.insert(buffer, known);
        }
    }
}

fn work(jobs: &Receiver<Job>, done: &Sender<Done>, wake: &Wake) {
    let mut work = Work {
        known: HashMap::new(),
        done,
        wake,
    };
    while let Ok(first) = jobs.recv() {
        let mut waiting = Waiting::new();
        for job in std::iter::once(first).chain(jobs.try_iter()) {
            match job {
                Job::Compare {
                    buffer,
                    path,
                    text,
                    reload,
                } => {
                    let reload = reload || waiting.get(&buffer).is_some_and(|w| w.2);
                    waiting.insert(buffer, (path, text, reload));
                }
                Job::Stage {
                    buffer,
                    path,
                    text,
                    ending,
                    pick,
                } => {
                    work.compare_all(&mut waiting);
                    let text = text.to_string();
                    work.run(buffer, |known| {
                        let staged = index::stage(&path, &known.base, (&text, ending), pick)?;
                        let message = staged.message();
                        known.staged.push(staged);
                        Ok(message)
                    });
                    waiting.insert(buffer, (path, Rope::from(text), true));
                }
                Job::UndoStage { buffer, path, text } => {
                    work.compare_all(&mut waiting);
                    work.run(buffer, |known| index::undo(&path, &mut known.staged));
                    waiting.insert(buffer, (path, text, true));
                }
                Job::Forget(buffer) => {
                    work.known.remove(&buffer);
                    waiting.remove(&buffer);
                }
            }
        }
        work.compare_all(&mut waiting);
    }
}
