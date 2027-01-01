//! How files differ from `HEAD` and the index, for a list of files such as
//! the tree. `git status` would run the repository's clean filters, so the
//! text of each file is hashed here with them off.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::git;

/// Files named in one call, well under the system's limit of arguments.
pub(super) const FILES_AT_ONCE: usize = 500;
/// Larger files are not read, so they get no state.
const MAX_HASHED_BYTES: u64 = 10 * 1024 * 1024;

/// How a file differs from the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Changed since the last commit or since it was staged.
    Modified,
    /// Staged, and not in the last commit.
    Added,
    /// In the last commit, and not in the folder any more.
    Deleted,
    /// Git doesn't track it and doesn't ignore it.
    Untracked,
}

/// The states of the changed files among `paths`, which are relative to
/// `root`. Unchanged and ignored files, links, and everything outside a
/// repository have none.
#[must_use]
pub fn file_states(root: &Path, paths: &[PathBuf]) -> BTreeMap<PathBuf, FileState> {
    let files: Vec<&str> = paths
        .iter()
        .filter(|path| is_small_file(&root.join(path)))
        .filter_map(|path| path.to_str())
        .collect();
    let mut states = BTreeMap::new();
    for some in files.chunks(FILES_AT_ONCE) {
        add_states(root, some, &mut states);
    }
    states
}

fn add_states(root: &Path, files: &[&str], states: &mut BTreeMap<PathBuf, FileState>) {
    let Some(staged) = listed(root, &["ls-files", "--stage", "-z"], files) else {
        return;
    };
    let staged = entries(&staged, 1);
    // A repository without a commit has no `HEAD`: all it holds is added.
    let committed = listed(root, &["ls-tree", "-z", "HEAD"], files).unwrap_or_default();
    let committed = entries(&committed, 2);
    let others = ["ls-files", "--others", "--exclude-standard", "-z"];
    for path in names(&listed(root, &others, files).unwrap_or_default()) {
        states.insert(PathBuf::from(path), FileState::Untracked);
    }
    let tracked: Vec<&str> = files
        .iter()
        .copied()
        .filter(|file| staged.contains_key(*file))
        .collect();
    let now = hashes(root, &tracked);
    for (file, hash) in tracked.iter().zip(now) {
        let object = &staged[*file];
        let state = match committed.get(*file) {
            None => FileState::Added,
            Some(old) if old != object || &hash != object => FileState::Modified,
            Some(_) => continue,
        };
        states.insert(PathBuf::from(file), state);
    }
}

/// Whether `path` is a regular file, not a link, and small enough to read.
pub(super) fn is_small_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_HASHED_BYTES)
}

fn listed(root: &Path, command: &[&str], files: &[&str]) -> Option<Vec<u8>> {
    let mut args = command.to_vec();
    args.push("--");
    args.extend_from_slice(files);
    git::read(root, &args)
}

pub(super) fn names(output: &[u8]) -> impl Iterator<Item = String> + '_ {
    output
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
}

/// `name -> object` of what `ls-files` or `ls-tree` printed, where the
/// object is field `object_at` before the tab.
pub(super) fn entries(output: &[u8], object_at: usize) -> HashMap<String, String> {
    names(output)
        .filter_map(|line| {
            let (fields, name) = line.split_once('\t')?;
            let object = fields.split(' ').nth(object_at)?;
            Some((name.to_owned(), object.to_owned()))
        })
        .collect()
}

/// The object name the text of each of `files` would have, in their order.
/// Empty when Git can't read one of them.
pub(super) fn hashes(root: &Path, files: &[&str]) -> Vec<String> {
    if files.is_empty() {
        return Vec::new();
    }
    let output = listed(root, &["hash-object", "--no-filters"], files).unwrap_or_default();
    String::from_utf8_lossy(&output)
        .lines()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
