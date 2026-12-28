//! The thread that reads the state of the file tree's folder, apart from the
//! one of the signs: the first read hashes every tracked file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use super::GitStatus;
use super::read::{Hashes, read};

/// Wakes the event loop when the state is ready.
type Wake = Arc<dyn Fn() + Send + Sync>;

struct Thread {
    folders: Sender<PathBuf>,
    done: Receiver<(PathBuf, GitStatus)>,
}

/// Keeps the state of one folder up to date.
#[derive(Default)]
pub(in crate::git_signs) struct TreeStatus {
    thread: Option<Thread>,
    /// The folder last read, and how often its tree had been listed then.
    asked: Option<(PathBuf, u64)>,
    status: Arc<GitStatus>,
}

impl TreeStatus {
    /// Reads `root` again when it is asked about next.
    pub(in crate::git_signs) fn forget(&mut self) {
        self.asked = None;
    }

    /// The state of the files under `root`, as far as it is known. It is read
    /// again when `root` or `listing` changes, or after [`Self::forget`].
    pub(in crate::git_signs) fn of(
        &mut self,
        root: &Path,
        listing: u64,
        wake: &Wake,
    ) -> Arc<GitStatus> {
        if let Some((folder, _)) = &self.asked
            && folder != root
        {
            self.status = Arc::default();
        }
        let asked = self.asked.as_ref();
        if asked.is_none_or(|(folder, at)| folder != root || *at != listing) {
            let thread = self.thread.get_or_insert_with(|| start(wake.clone()));
            let _ = thread.folders.send(root.to_path_buf());
            self.asked = Some((root.to_path_buf(), listing));
        }
        let done = self.thread.as_ref().map(|thread| thread.done.try_iter());
        for (folder, status) in done.into_iter().flatten() {
            if folder == root {
                self.status = Arc::new(status);
            }
        }
        Arc::clone(&self.status)
    }
}

fn start(wake: Wake) -> Thread {
    let (folders, asked) = mpsc::channel::<PathBuf>();
    let (say, done) = mpsc::channel();
    // Without a thread no marks show.
    let spawned = std::thread::Builder::new()
        .name("git-status".to_owned())
        .spawn(move || {
            let mut hashes = Hashes::default();
            let mut last = None;
            while let Ok(first) = asked.recv() {
                // Only the newest ask counts.
                let folder = asked.try_iter().last().unwrap_or(first);
                if last.as_ref() != Some(&folder) {
                    hashes = Hashes::default();
                    last = Some(folder.clone());
                }
                let status = read(&folder, &mut hashes);
                if say.send((folder, status)).is_ok() {
                    wake();
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("git marks of the file tree are off: {error}");
    }
    Thread { folders, done }
}
