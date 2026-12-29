//! The Git mark of each file in the tree, read away from the typing thread.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use ruvi_core::git_signs::{FileState, file_states};

/// Wakes the event loop when marks are ready.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Read {
    /// The latest request; answers to older ones are dropped.
    request: u64,
    /// By full path.
    states: BTreeMap<PathBuf, FileState>,
}

#[derive(Clone, Default)]
pub(super) struct Marks {
    read: Arc<Mutex<Read>>,
    /// `None` until the host gives one: then nothing is read.
    wake: Option<Wake>,
}

impl Marks {
    pub(super) fn set_wake(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }

    /// Reads the states of `files`, which are inside `root`.
    pub(super) fn request(&self, root: &Path, files: Vec<PathBuf>) {
        let Some(wake) = self.wake.clone() else {
            return;
        };
        let request = {
            let mut read = lock(&self.read);
            read.request += 1;
            read.request
        };
        let (shared, root) = (Arc::clone(&self.read), root.to_path_buf());
        // Without a thread there are no marks, and the tree works all the same.
        let _ = thread::Builder::new()
            .name("file-tree-git".to_owned())
            .spawn(move || {
                let relative: Vec<PathBuf> = files
                    .iter()
                    .filter_map(|path| path.strip_prefix(&root).ok())
                    .map(Path::to_path_buf)
                    .collect();
                let states = file_states(&root, &relative);
                let mut read = lock(&shared);
                if read.request == request {
                    read.states = states
                        .into_iter()
                        .map(|(path, state)| (root.join(path), state))
                        .collect();
                    drop(read);
                    wake();
                }
            });
    }

    pub(super) fn of(&self, path: &Path) -> Option<FileState> {
        lock(&self.read).states.get(path).copied()
    }
}

fn lock(read: &Mutex<Read>) -> MutexGuard<'_, Read> {
    read.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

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

        marks.request(dir.path(), vec![file.clone()]);

        waiting
            .recv_timeout(Duration::from_secs(10))
            .expect("marks are ready");
        assert_eq!(marks.of(&file), Some(FileState::Untracked));
    }
}
