//! The thread's side of the Git worker.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use ropey::Rope;

use super::{DiffBase, Thread, Wake};
use crate::buffer::LineEnding;
use crate::editor::BufferId;
use crate::git_signs::base::{self, Base};
use crate::git_signs::blame::{self, BlameCommit, HeadBlame};
use crate::git_signs::index::{self, Staged};
use crate::git_signs::{GitMarks, GitPick, NO_CHANGE, compare, untracked, with_unix_breaks};

/// Told for a file that is not in a repository, or that Git ignores.
const NOT_IN_GIT: &str = "Git doesn't have this file";

pub(super) enum Job {
    Compare {
        buffer: BufferId,
        path: PathBuf,
        text: Rope,
        /// Read the index again, not only compare.
        reload: bool,
        /// Say who wrote each line too.
        blame: bool,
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
    Blame {
        buffer: BufferId,
        path: PathBuf,
        text: Rope,
        row: usize,
    },
    Diff {
        buffer: BufferId,
        path: PathBuf,
        base: DiffBase,
    },
    Forget(BufferId),
}

pub(super) enum Done {
    Marks {
        buffer: BufferId,
        path: PathBuf,
        marks: GitMarks,
    },
    /// What a command did, or why it did nothing.
    Message(String),
    /// Who last changed a line; `None` for one not committed.
    Blame {
        buffer: BufferId,
        row: usize,
        told: Option<BlameCommit>,
    },
    /// An earlier text of a buffer, to compare it with.
    View {
        buffer: BufferId,
        base: DiffBase,
        text: String,
    },
}

pub(super) fn start(wake: Wake) -> Thread {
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
    /// The history of the file, read when first asked for.
    history: Option<Result<Arc<HeadBlame>, String>>,
}

impl Known {
    fn history(&mut self) -> Result<Arc<HeadBlame>, String> {
        let history = self
            .history
            .get_or_insert_with(|| HeadBlame::read(&self.path).map(Arc::new));
        history.clone()
    }
}

/// The newest text of a buffer that waits to be compared.
struct Waits {
    path: PathBuf,
    text: Rope,
    reload: bool,
    blame: bool,
}

type Waiting = BTreeMap<BufferId, Waits>;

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

    /// Whether the last marks of `buffer` carried the blame.
    fn wants_blame(&self, buffer: BufferId) -> bool {
        self.known
            .get(&buffer)
            .is_some_and(|k| k.marks.blame.is_some())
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
        for (buffer, waits) in std::mem::take(waiting) {
            self.compare(buffer, waits);
        }
    }

    fn compare(&mut self, buffer: BufferId, waits: Waits) {
        let Waits {
            path,
            text,
            reload,
            blame,
        } = waits;
        let old = self.known.remove(&buffer).filter(|k| k.path == path);
        let (base, last, staged, history) = match old {
            Some(k) if !reload => (k.base, Some(k.marks), k.staged, k.history),
            Some(k) => (base::read(&path), Some(k.marks), k.staged, None),
            None => (base::read(&path), None, Vec::new(), None),
        };
        let text = text.to_string();
        let mut marks = match &base {
            Base::Indexed { text: indexed, .. } => GitMarks {
                indexed: Some(indexed.clone()),
                ..compare(indexed, &text)
            },
            Base::Untracked => untracked(&text),
            Base::Nothing => GitMarks::default(),
        };
        let mut known = Known {
            path,
            base,
            marks: GitMarks::default(),
            staged,
            history,
        };
        if blame && matches!(known.base, Base::Indexed { .. }) {
            marks.blame = known.history().ok().map(|h| Arc::new(h.of(&text)));
        }
        if last.as_ref() != Some(&marks) {
            self.send(Done::Marks {
                buffer,
                path: known.path.clone(),
                marks: marks.clone(),
            });
        }
        known.marks = marks;
        self.known.insert(buffer, known);
    }

    fn blame(&mut self, buffer: BufferId, path: &Path, text: &Rope, row: usize) {
        let history = match self.known.get_mut(&buffer) {
            Some(known) if known.path == path => known.history(),
            _ => return,
        };
        self.send(match history {
            Ok(history) => Done::Blame {
                buffer,
                row,
                told: history.of(&text.to_string()).commit(row).cloned(),
            },
            Err(why) => Done::Message(why),
        });
    }

    fn view(&mut self, buffer: BufferId, path: &Path, base: DiffBase) {
        let Some(known) = self.known.get(&buffer) else {
            return;
        };
        let text = match (&known.base, base) {
            (Base::Nothing, _) => None,
            (Base::Indexed { text, .. }, DiffBase::Index) => Some(text.to_string()),
            (Base::Untracked, DiffBase::Index) => Some(String::new()),
            // A file new since the last commit was empty there.
            (_, DiffBase::Head) => Some(committed(path).unwrap_or_default()),
        };
        self.send(match text {
            Some(text) => Done::View {
                buffer,
                base,
                text: with_unix_breaks(&text).into_owned(),
            },
            None => Done::Message(NOT_IN_GIT.to_owned()),
        });
    }
}

/// The text of the file at `path` in the last commit.
fn committed(path: &Path) -> Option<String> {
    let resolved = path.canonicalize();
    let path = resolved.as_deref().unwrap_or(path);
    blame::head_text(path.parent()?, path.file_name()?.to_str()?)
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
                    blame,
                } => {
                    let reload = reload || waiting.get(&buffer).is_some_and(|w| w.reload);
                    let waits = Waits {
                        path,
                        text,
                        reload,
                        blame,
                    };
                    waiting.insert(buffer, waits);
                }
                Job::Stage {
                    buffer,
                    path,
                    text,
                    ending,
                    pick,
                } => {
                    work.compare_all(&mut waiting);
                    let blame = work.wants_blame(buffer);
                    let text = text.to_string();
                    work.run(buffer, |known| {
                        let staged = index::stage(&path, &known.base, (&text, ending), pick)?;
                        let message = staged.message();
                        known.staged.push(staged);
                        Ok(message)
                    });
                    let waits = Waits {
                        path,
                        text: Rope::from(text),
                        reload: true,
                        blame,
                    };
                    waiting.insert(buffer, waits);
                }
                Job::UndoStage { buffer, path, text } => {
                    work.compare_all(&mut waiting);
                    let blame = work.wants_blame(buffer);
                    work.run(buffer, |known| index::undo(&path, &mut known.staged));
                    let waits = Waits {
                        path,
                        text,
                        reload: true,
                        blame,
                    };
                    waiting.insert(buffer, waits);
                }
                Job::Blame {
                    buffer,
                    path,
                    text,
                    row,
                } => {
                    work.compare_all(&mut waiting);
                    work.blame(buffer, &path, &text, row);
                }
                Job::Diff { buffer, path, base } => {
                    work.compare_all(&mut waiting);
                    work.view(buffer, &path, base);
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
