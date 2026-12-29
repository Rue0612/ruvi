//! The Git mark of each file in the tree, read away from the typing thread.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use ruvi_core::git_signs::{FileState, file_states};

/// Wakes the event loop when marks are ready.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The states of files named from a root, as [`file_states`] tells them.
type Reader = fn(&Path, &[PathBuf]) -> BTreeMap<PathBuf, FileState>;

/// By full path.
type States = Arc<Mutex<BTreeMap<PathBuf, FileState>>>;

struct Job {
    root: PathBuf,
    files: Vec<PathBuf>,
}

pub(super) struct Marks {
    states: States,
    reader: Reader,
    /// The one thread that reads; `None` until the host gives a [`Wake`].
    jobs: Option<Sender<Job>>,
    /// The files of the latest request, read or about to be.
    asked: BTreeSet<PathBuf>,
}

impl Default for Marks {
    fn default() -> Self {
        Self {
            states: States::default(),
            reader: file_states,
            jobs: None,
            asked: BTreeSet::new(),
        }
    }
}

impl Marks {
    /// Starts the thread that reads, which sleeps until files are asked for.
    pub(super) fn set_wake(&mut self, wake: Wake) {
        let (jobs, waiting) = mpsc::channel();
        let (states, reader) = (Arc::clone(&self.states), self.reader);
        // Without a thread there are no marks, and the tree works all the same.
        let spawned = thread::Builder::new()
            .name("file-tree-git".to_owned())
            .spawn(move || read_latest(&waiting, reader, &states, &wake));
        self.jobs = spawned.is_ok().then_some(jobs);
    }

    /// Reads the states of `files`, which are inside `root`. Unless they may
    /// have changed (`fresh`), files already asked for are not read again.
    pub(super) fn request(&mut self, root: &Path, files: Vec<PathBuf>, fresh: bool) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        if !fresh && files.iter().all(|file| self.asked.contains(file)) {
            return;
        }
        self.asked = files.iter().cloned().collect();
        let job = Job {
            root: root.to_path_buf(),
            files,
        };
        // A thread that is gone leaves the marks as they are.
        let _ = jobs.send(job);
    }

    /// Makes the next request read all its files, which may have changed.
    pub(super) fn forget(&mut self) {
        self.asked.clear();
    }

    pub(super) fn of(&self, path: &Path) -> Option<FileState> {
        lock(&self.states).get(path).copied()
    }
}

/// Reads one request at a time, so no more than one Git runs for the tree,
/// and skips those that a newer one replaced meanwhile.
fn read_latest(jobs: &Receiver<Job>, reader: Reader, states: &States, wake: &Wake) {
    while let Ok(job) = jobs.recv() {
        let job = jobs.try_iter().last().unwrap_or(job);
        let relative: Vec<PathBuf> = job
            .files
            .iter()
            .filter_map(|path| path.strip_prefix(&job.root).ok())
            .map(Path::to_path_buf)
            .collect();
        let read = reader(&job.root, &relative)
            .into_iter()
            .map(|(path, state)| (job.root.join(path), state))
            .collect();
        *lock(states) = read;
        wake();
    }
}

fn lock(states: &States) -> MutexGuard<'_, BTreeMap<PathBuf, FileState>> {
    states.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn marks_arrive_and_wake_the_editor() {
        let dir = tempfile::tempdir().expect("a folder");
        let status = Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .expect("git runs");
        assert!(status.success());
        let file = dir.path().join("loose");
        std::fs::write(&file, "a\n").expect("a file");
        let (woke, waiting) = mpsc::channel();
        let mut marks = Marks::default();
        marks.set_wake(Arc::new(move || {
            let _ = woke.send(());
        }));

        marks.request(dir.path(), vec![file.clone()], true);

        waiting
            .recv_timeout(Duration::from_secs(10))
            .expect("marks are ready");
        assert_eq!(marks.of(&file), Some(FileState::Untracked));
    }

    static READS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    static GATE: Mutex<()> = Mutex::new(());

    /// A read that takes as long as the test holds [`GATE`].
    fn slow(_: &Path, files: &[PathBuf]) -> BTreeMap<PathBuf, FileState> {
        READS.lock().expect("reads").push(files.len());
        drop(GATE.lock());
        BTreeMap::new()
    }

    #[test]
    fn many_requests_make_one_read_at_a_time_of_the_latest() {
        let held = GATE.lock().expect("the gate");
        let (woke, waiting) = mpsc::channel();
        let mut marks = Marks {
            reader: slow,
            ..Marks::default()
        };
        marks.set_wake(Arc::new(move || {
            let _ = woke.send(());
        }));
        let root = Path::new("/r");
        let files = |n: usize| (0..n).map(|i| root.join(i.to_string())).collect();

        marks.request(root, files(40), true);
        let end = Instant::now() + Duration::from_secs(10);
        while READS.lock().expect("reads").is_empty() {
            assert!(Instant::now() < end, "the first read starts");
            thread::sleep(Duration::from_millis(2));
        }
        for n in (1..=30).rev() {
            marks.request(root, files(n), true);
        }
        // Keys that only narrow what was asked for read nothing.
        marks.request(root, files(1), false);
        drop(held);
        for _ in 0..2 {
            waiting
                .recv_timeout(Duration::from_secs(10))
                .expect("a read ends");
        }

        assert!(waiting.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(*READS.lock().expect("reads"), [40, 1]);
    }
}
