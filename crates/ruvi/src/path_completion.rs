//! File paths in the completion menu: finds the path being typed and lists
//! its folder.
//!
//! A path has a `/`. It starts at a quote or after a blank, and is relative to
//! the folder of the file being edited, unless it starts with `/`, `~/` or
//! `$NAME/`. The folder is listed on another thread, since a disk may take
//! long to answer.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::latest_job::LatestJob;

/// Entries of one folder that are listed.
const MAX_ENTRIES: usize = 10_000;

/// Characters that end a path outside quotes, besides blanks.
const ENDS_PATH: &str = "()[]{}<>,;=|\"'`:*?";
const QUOTES: &str = "\"'`";

/// The path being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TypedPath {
    /// The folder whose entries can follow.
    pub(crate) folder: PathBuf,
    /// The start of the name, after the last `/`.
    pub(crate) name: String,
}

/// The path that `line` (up to the cursor) ends with. `base` is the folder of
/// the file, and `env` reads an environment variable.
pub(crate) fn typed_path(
    line: &str,
    base: &Path,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<TypedPath> {
    let (start, quoted) = path_start(line);
    let (before, path) = line.split_at(start);
    let slash = path.rfind('/')?;
    let (folder, name) = (&path[..=slash], &path[slash + 1..]);
    let folder = if folder.starts_with("./") || folder.starts_with("../") {
        base.join(folder)
    } else if let Some(rest) = folder.strip_prefix("~/") {
        PathBuf::from(env("HOME")?).join(rest)
    } else if let Some(rest) = folder.strip_prefix('$') {
        let (name, rest) = rest.split_once('/')?;
        PathBuf::from(env(name).filter(|value| !value.is_empty())?).join(rest)
    } else if folder.starts_with('/') {
        if !quoted && !is_root(before, path) {
            return None;
        }
        PathBuf::from(folder)
    } else if quoted {
        base.join(folder)
    } else {
        // `and/or`
        return None;
    };
    Some(TypedPath {
        folder,
        name: name.to_owned(),
    })
}

/// Where the last word of `line` starts, and whether a quote opened it.
fn path_start(line: &str) -> (usize, bool) {
    let mut open = None;
    for (at, ch) in line.char_indices() {
        match open {
            Some((_, quote)) if quote == ch => open = None,
            None if QUOTES.contains(ch) && !follows_word(line, at) => open = Some((at + 1, ch)),
            _ => {}
        }
    }
    if let Some((start, _)) = open {
        return (start, true);
    }
    let ends = |ch: char| ch.is_whitespace() || ENDS_PATH.contains(ch);
    let end = line.char_indices().rfind(|&(_, ch)| ends(ch));
    (end.map_or(0, |(at, ch)| at + ch.len_utf8()), false)
}

/// The `'` of `don't` opens nothing.
fn follows_word(line: &str, at: usize) -> bool {
    line[at..].starts_with('\'') && line[..at].ends_with(char::is_alphanumeric)
}

/// Whether the `/` that starts `path` is the root folder. It isn't in a
/// comment, an address, `</div>`, `1 /2` or `) /2`.
fn is_root(before: &str, path: &str) -> bool {
    let text = before.trim_end();
    let starts_comment = path.starts_with("//") || (text.is_empty() && path == "/");
    let divides = text.ends_with(|ch: char| ch.is_ascii_digit() || ch == ')');
    !(starts_comment || divides || before.ends_with('<') || before.ends_with(':'))
}

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathEntry {
    pub(crate) name: String,
    pub(crate) is_folder: bool,
}

/// What a folder holds, folders first. Hidden entries only when `hidden`.
/// Names that aren't text, or that hold control characters, are left out.
fn list(folder: &Path, hidden: bool, wanted: &dyn Fn() -> bool) -> Option<Vec<PathEntry>> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Some(found);
    };
    for entry in entries.flatten().take(MAX_ENTRIES) {
        if !wanted() {
            return None;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.contains(char::is_control) || (name.starts_with('.') && !hidden) {
            continue;
        }
        let is_folder = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()));
        found.push(PathEntry { name, is_folder });
    }
    found.sort_by_cached_key(|entry| (!entry.is_folder, entry.name.to_lowercase()));
    Some(found)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Question {
    folder: PathBuf,
    hidden: bool,
}

/// Lists the folders of typed paths, one at a time.
#[derive(Debug)]
pub(crate) struct PathLister {
    jobs: LatestJob<Question, Vec<PathEntry>>,
    asked: Option<Question>,
    answer: Option<Vec<PathEntry>>,
    /// Whether the entries show with icons (`have_nerd_font`).
    pub(crate) icons: bool,
}

impl PathLister {
    pub(crate) fn new(icons: bool, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let work = |question: &Question, wanted: &dyn Fn() -> bool| {
            list(&question.folder, question.hidden, wanted)
        };
        Self {
            jobs: LatestJob::new("ruvi-path-completion", work, wake),
            asked: None,
            answer: None,
            icons,
        }
    }

    /// What can follow `path`, or `None` while the folder is being read. It is
    /// read once until [`forget`](Self::forget).
    pub(crate) fn entries(&mut self, path: &TypedPath) -> Option<&[PathEntry]> {
        let question = Question {
            folder: path.folder.clone(),
            hidden: path.name.starts_with('.'),
        };
        if self.asked.as_ref() != Some(&question) {
            self.answer = None;
            self.asked = Some(question.clone());
            self.jobs.ask(question);
        }
        if self.answer.is_none() {
            self.answer = self.jobs.take();
        }
        self.answer.as_deref()
    }

    /// No path is being typed: the next one reads its folder again.
    pub(crate) fn forget(&mut self) {
        if self.asked.take().is_some() {
            self.answer = None;
            self.jobs.cancel();
        }
    }
}

#[cfg(test)]
#[path = "path_completion_tests.rs"]
mod tests;
