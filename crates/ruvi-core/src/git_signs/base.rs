//! What the Git index holds for a file.

use std::path::Path;
use std::sync::Arc;

use super::git;
use crate::git_internals::is_git_internal;

/// Modes of regular files in the index; links and submodules get no signs.
const FILE_MODES: [&str; 2] = ["100644", "100755"];

/// A file's entry in the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    /// One of [`FILE_MODES`].
    pub(super) mode: String,
    /// The name of the object with its text.
    pub(super) object: String,
}

/// What a buffer is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Base {
    /// The file is in the index.
    Indexed {
        /// Its text there. Bytes that are not UTF-8 are replaced.
        text: Arc<str>,
        /// Whether `text` is exactly what the index holds.
        exact: bool,
        entry: Entry,
    },
    /// A file of a repository that Git doesn't track and doesn't ignore.
    Untracked,
    /// Nothing: no repository, an ignored or unmerged file, or no `git`.
    Nothing,
}

/// What the index holds for the file at `path`.
pub(super) fn read(path: &Path) -> Base {
    // A link into a repository is compared as the file it leads to.
    let resolved = path.canonicalize();
    let path = resolved.as_deref().unwrap_or(path);
    if is_git_internal(path) {
        return Base::Nothing;
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Base::Nothing;
    };
    let Some(staged) = git::read(dir, &["ls-files", "--stage", "-z", "--", name]) else {
        return Base::Nothing;
    };
    if staged.is_empty() {
        let args = [
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            name,
        ];
        return match git::read(dir, &args) {
            Some(listed) if !listed.is_empty() => Base::Untracked,
            _ => Base::Nothing,
        };
    }
    let Some(entry) = parse_entry(&staged) else {
        return Base::Nothing;
    };
    match git::read(dir, &["cat-file", "blob", &entry.object]) {
        Some(blob) => {
            let text = String::from_utf8_lossy(&blob);
            Base::Indexed {
                exact: text.as_bytes() == blob,
                text: text.into(),
                entry,
            }
        }
        None => Base::Nothing,
    }
}

/// The entry of a regular file in what `ls-files --stage -z` printed:
/// `<mode> <object> <stage>\t<name>`. A stage above 0 is a conflict.
fn parse_entry(staged: &[u8]) -> Option<Entry> {
    let staged = String::from_utf8_lossy(staged);
    let mut fields = staged.split_ascii_whitespace();
    let (mode, object, stage) = (fields.next()?, fields.next()?, fields.next()?);
    (FILE_MODES.contains(&mode) && stage == "0").then(|| Entry {
        mode: mode.to_owned(),
        object: object.to_owned(),
    })
}
