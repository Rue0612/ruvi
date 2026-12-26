//! The thread that reads the index and compares buffers with it, so that
//! typing never waits for `git` or for a diff. It sleeps until a buffer
//! changes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use ropey::Rope;

use super::base::{self, Base};
use super::{GitMarks, compare, untracked};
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
    Forget(BufferId),
}

struct Done {
    buffer: BufferId,
    path: PathBuf,
    marks: GitMarks,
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
}

impl GitSignsWorker {
    /// A worker that calls `wake` when there are new marks to apply.
    #[must_use]
    pub fn new(wake: Wake) -> Self {
        Self {
            wake,
            thread: None,
            sent: HashMap::new(),
            stale: HashSet::new(),
        }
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
            let current = self.sent.get(&done.buffer);
            if current.is_some_and(|(_, path)| *path == done.path) {
                redraw |= editor.set_git_marks(done.buffer, done.marks);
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
}

fn work(jobs: &Receiver<Job>, done: &Sender<Done>, wake: &Wake) {
    let mut known: HashMap<BufferId, Known> = HashMap::new();
    while let Ok(first) = jobs.recv() {
        // Only the newest text of each buffer matters.
        let mut waiting: BTreeMap<BufferId, (PathBuf, Rope, bool)> = BTreeMap::new();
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
                Job::Forget(buffer) => {
                    known.remove(&buffer);
                    waiting.remove(&buffer);
                }
            }
        }
        for (buffer, (path, text, reload)) in waiting {
            let fresh = reload || known.get(&buffer).is_none_or(|k| k.path != path);
            let (base, last) = match known.remove(&buffer) {
                Some(k) if !fresh => (k.base, Some(k.marks)),
                Some(k) => (base::read(&path), Some(k.marks)),
                None => (base::read(&path), None),
            };
            let marks = match &base {
                Base::Indexed(indexed) => compare(indexed, &text.to_string()),
                Base::Untracked => untracked(&text.to_string()),
                Base::Nothing => GitMarks::default(),
            };
            if last.as_ref() != Some(&marks) {
                let _ = done.send(Done {
                    buffer,
                    path: path.clone(),
                    marks: marks.clone(),
                });
                wake();
            }
            known.insert(buffer, Known { path, base, marks });
        }
    }
}
