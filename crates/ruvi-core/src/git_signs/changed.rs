//! Every file of a project that differs from the last commit, for a list.
//! Like [`file_states`](super::file_states), it runs no filter, which
//! `git status` would.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::files::{FILES_AT_ONCE, entries, hashes, is_small_file, names};
use super::{FileState, git};

/// The mode of a repository inside this one.
const SUBMODULE: &str = "160000";
/// The tag of a file that a sparse checkout leaves out of the folder.
const LEFT_OUT: &str = "S";
/// Fields of `ls-files -t --stage`: the tag, the mode, the object, the stage.
const STAGED_TAG: usize = 0;
const STAGED_MODE: usize = 1;
const STAGED_OBJECT: usize = 2;
/// The object among the fields of `ls-tree`.
const COMMITTED_OBJECT: usize = 2;

/// Why the changed files can't be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untold {
    /// The folder is in no repository.
    NoRepository,
    /// Git failed, took too long or had too much to say.
    Failed,
    /// Nobody waits for the answer any more.
    Cancelled,
}

/// The states of the files in `root` that differ from the last commit, by
/// their path from there. Links whose target changed, files over 10 MiB,
/// those nobody may read and names that aren't UTF-8 are left out.
pub fn changed_files(
    root: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<BTreeMap<PathBuf, FileState>, Untold> {
    let asked = |args: &[&str]| {
        if cancelled() {
            return Err(Untold::Cancelled);
        }
        Ok(git::read(root, args))
    };
    asked(&["rev-parse", "--git-dir"])?.ok_or(Untold::NoRepository)?;
    let staged = asked(&["ls-files", "-t", "--stage", "-z"])?.ok_or(Untold::Failed)?;
    // A repository without a commit has no `HEAD`: all it holds is added.
    let committed = match asked(&["rev-parse", "--verify", "--quiet", "HEAD"])? {
        Some(_) => asked(&["ls-tree", "-r", "-z", "HEAD"])?.ok_or(Untold::Failed)?,
        None => Vec::new(),
    };
    let others = ["ls-files", "--others", "--exclude-standard", "-z"];
    let others = asked(&others)?.ok_or(Untold::Failed)?;

    let mut states = BTreeMap::new();
    let [tags, modes, objects] =
        [STAGED_TAG, STAGED_MODE, STAGED_OBJECT].map(|field| entries(&staged, field));
    let committed = entries(&committed, COMMITTED_OBJECT);
    let mut same_in_index = Vec::new();
    for (name, object) in objects.iter().filter(|(name, _)| is_readable(name)) {
        if modes[name] == SUBMODULE {
            continue;
        }
        let path = root.join(name);
        let state = match committed.get(name) {
            _ if tags[name] != LEFT_OUT && is_gone(&path) => FileState::Deleted,
            None => FileState::Added,
            Some(old) if old != object => FileState::Modified,
            Some(_) => {
                if tags[name] != LEFT_OUT && is_small_file(&path) && may_read(&path) {
                    same_in_index.push(name.as_str());
                }
                continue;
            }
        };
        states.insert(PathBuf::from(name), state);
    }
    for name in committed.keys().filter(|name| is_readable(name)) {
        if !objects.contains_key(name) && is_gone(&root.join(name)) {
            states.insert(PathBuf::from(name), FileState::Deleted);
        }
    }
    for name in names(&others) {
        // A repository inside this one is named as a folder.
        if is_readable(&name) && !name.ends_with('/') {
            states.insert(PathBuf::from(name), FileState::Untracked);
        }
    }
    for some in same_in_index.chunks(FILES_AT_ONCE) {
        if cancelled() {
            return Err(Untold::Cancelled);
        }
        let now = hashes(root, some);
        if now.len() != some.len() {
            return Err(Untold::Failed);
        }
        for (&name, hash) in some.iter().zip(now) {
            if hash != objects[name] {
                states.insert(PathBuf::from(name), FileState::Modified);
            }
        }
    }
    Ok(states)
}

/// Whether `name` is the one that Git printed: what isn't UTF-8 was replaced.
fn is_readable(name: &str) -> bool {
    !name.contains(char::REPLACEMENT_CHARACTER)
}

fn is_gone(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|err| matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

/// Whether Git can read `path`: one file it can't read fails the others.
#[cfg(unix)]
fn may_read(path: &Path) -> bool {
    use rustix::fs::{Access, access};

    access(path, Access::READ_OK).is_ok()
}

#[cfg(not(unix))]
const fn may_read(_: &Path) -> bool {
    true
}

#[cfg(test)]
#[path = "changed_tests.rs"]
mod tests;
