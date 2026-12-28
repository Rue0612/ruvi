//! Asking Git what it has, and comparing it with the disk.

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{FileState, GitStatus};
use crate::git_signs::git;

/// The largest file that is hashed: a larger one gets no mark.
const MAX_HASHED_BYTES: u64 = 100 * 1024 * 1024;
/// How many files one `git hash-object` reads.
const BATCH: usize = 256;
/// The mode of a file that can be run.
const EXECUTABLE: &str = "100755";
/// The mode of one that can't.
const PLAIN: &str = "100644";

/// What tells that a file is still the one that was hashed.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    /// On Unix, what a program that sets the time back can't keep.
    changed: (i64, i64),
}

impl Stamp {
    fn of(file: &Metadata) -> Self {
        Self {
            size: file.len(),
            modified: file.modified().ok(),
            changed: changed(file),
        }
    }
}

#[cfg(unix)]
fn changed(file: &Metadata) -> (i64, i64) {
    use std::os::unix::fs::MetadataExt as _;
    (file.ctime(), file.ctime_nsec())
}

#[cfg(not(unix))]
const fn changed(_file: &Metadata) -> (i64, i64) {
    (0, 0)
}

/// Whether the file can be run, where that is something a file says.
#[cfg(unix)]
fn mode_changed(file: &Metadata, mode: &str) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    (file.permissions().mode() & 0o100 != 0) != (mode == EXECUTABLE)
}

#[cfg(not(unix))]
const fn mode_changed(_file: &Metadata, _mode: &str) -> bool {
    false
}

/// The names of the objects of files already hashed.
#[derive(Default)]
pub(super) struct Hashes(HashMap<PathBuf, (Stamp, String)>);

/// An entry of the index that may have changed on disk.
struct Tracked {
    name: String,
    object: String,
    stamp: Stamp,
}

/// The files under `root` that differ from Git; nothing outside a repository.
pub(super) fn read(root: &Path, hashes: &mut Hashes) -> GitStatus {
    let mut status = GitStatus::default();
    let Some(listed) = git::read(root, &["ls-files", "--stage", "-z"]) else {
        return status;
    };
    let unhashed = compare_index(root, &listed, hashes, &mut status);
    hash(root, &unhashed, hashes, &mut status);
    staged(root, &mut status);
    let others = ["ls-files", "--others", "--exclude-standard", "-z"];
    for name in git::read(root, &others).iter().flat_map(|out| fields(out)) {
        status.mark(PathBuf::from(name), FileState::Untracked);
    }
    status
}

/// What a `-z` list holds. Names that are not UTF-8 are left out.
fn fields(listed: &[u8]) -> impl Iterator<Item = &str> {
    let fields = listed.split(|&byte| byte == 0);
    fields
        .filter(|field| !field.is_empty())
        .filter_map(|field| std::str::from_utf8(field).ok())
}

/// Marks what the disk already shows about the entries of the index, and
/// returns those whose text must be hashed.
fn compare_index(
    root: &Path,
    listed: &[u8],
    hashes: &Hashes,
    status: &mut GitStatus,
) -> Vec<Tracked> {
    let mut unhashed = Vec::new();
    for entry in fields(listed) {
        // `<mode> <object> <stage>\t<name>`
        let Some((about, name)) = entry.split_once('\t') else {
            continue;
        };
        let mut about = about.split(' ');
        let (Some(mode), Some(object), Some(stage)) = (about.next(), about.next(), about.next())
        else {
            continue;
        };
        if stage != "0" {
            status.mark(PathBuf::from(name), FileState::Conflict);
            continue;
        }
        // Links and submodules get no mark.
        if mode != PLAIN && mode != EXECUTABLE {
            continue;
        }
        let Ok(file) = fs::symlink_metadata(root.join(name)) else {
            status.mark(PathBuf::from(name), FileState::Deleted);
            continue;
        };
        if !file.is_file() || file.len() > MAX_HASHED_BYTES {
            continue;
        }
        let stamp = Stamp::of(&file);
        match hashes.0.get(Path::new(name)) {
            _ if mode_changed(&file, mode) => {
                status.mark(PathBuf::from(name), FileState::Modified);
            }
            Some((known, hashed)) if *known == stamp => {
                if hashed != object {
                    status.mark(PathBuf::from(name), FileState::Modified);
                }
            }
            // `--stdin-paths` reads one name a line.
            _ if name.contains('\n') => {}
            _ => unhashed.push(Tracked {
                name: name.to_owned(),
                object: object.to_owned(),
                stamp,
            }),
        }
    }
    unhashed
}

/// Hashes the files of `unhashed` and marks those that are not what the index
/// holds.
fn hash(root: &Path, unhashed: &[Tracked], hashes: &mut Hashes, status: &mut GitStatus) {
    for batch in unhashed.chunks(BATCH) {
        let names: String = batch.iter().map(|t| format!("./{}\n", t.name)).collect();
        let args = ["hash-object", "--no-filters", "--stdin-paths"];
        let Ok(said) = git::write(root, &args, names.into_bytes()) else {
            continue;
        };
        let said = String::from_utf8_lossy(&said);
        // Warnings come with the names of the objects.
        let objects = said
            .lines()
            .filter(|line| line.bytes().all(|b| b.is_ascii_hexdigit()));
        let objects: Vec<&str> = objects.collect();
        if objects.len() != batch.len() {
            continue;
        }
        for (tracked, object) in batch.iter().zip(objects) {
            let name = PathBuf::from(&tracked.name);
            if object != tracked.object {
                status.mark(name.clone(), FileState::Modified);
            }
            hashes.0.insert(name, (tracked.stamp, object.to_owned()));
        }
    }
}

/// Marks what the index has and the last commit doesn't.
fn staged(root: &Path, status: &mut GitStatus) {
    let args = [
        "diff-index",
        "--cached",
        "--name-status",
        "--no-renames",
        "--ignore-submodules=all",
        "--relative",
        "-z",
        "HEAD",
        "--",
    ];
    let listed = git::read(root, &args).or_else(|| {
        // Before the first commit everything in the index is new.
        let all = git::read(root, &["ls-files", "-z"])?;
        let added = fields(&all).flat_map(|name| ["A", name]);
        Some(added.collect::<Vec<_>>().join("\0").into_bytes())
    });
    let Some(listed) = listed else {
        return;
    };
    let mut listed = fields(&listed);
    while let (Some(kind), Some(name)) = (listed.next(), listed.next()) {
        let state = match kind {
            "A" => FileState::Added,
            _ => FileState::Staged,
        };
        // A change on disk says more than what was staged before it.
        status.mark(PathBuf::from(name), state);
    }
}
