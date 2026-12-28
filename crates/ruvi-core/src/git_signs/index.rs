//! Writing to the Git index: staging changes and undoing that.
//!
//! The new text goes in as an object, and then `git apply --cached` swaps
//! the entry. A binary patch names the object it replaces, and `git` checks
//! that while it holds the lock of the index, so a `git add` that lands
//! meanwhile is never lost. The file itself is not touched.

use std::ops::Range;
use std::path::Path;

use super::base::{self, Base, Entry};
use super::hunks::{GitPick, changes, edits, only_break, picked};
use super::{NO_CHANGE, count_changes, git};
use crate::buffer::LineEnding;

/// Told when the index holds something else than what was on screen.
const INDEX_CHANGED: &str = "The Git index changed meanwhile: look at the change again";
const NOTHING_TO_UNDO: &str = "Nothing staged here to undo";
const COMMITTED: &str = "Already committed: nothing staged here to undo";
const NOT_UTF8: &str = "This file is not UTF-8: stage it with git add";
const NOT_IN_GIT: &str = "Git ignores this file, or it has a conflict";
/// The hook `git` runs after it writes the index.
const INDEX_HOOK: &str = "post-index-change";
const NO_CONFIG: &str = "Not staged: Git can't read its configuration here";
/// Attributes that make the index hold something else than the file.
const REWRITING: [&str; 3] = ["filter", "ident", "working-tree-encoding"];
const NEW_FILE_MODE: &str = "100644";
const NEW_PROGRAM_MODE: &str = "100755";

/// A change of the index this session made.
#[derive(Clone, Debug)]
pub(super) struct Staged {
    /// What the index held before; `None` for a file new to it.
    before: Option<Entry>,
    after: Entry,
    /// The commit it was staged on top of.
    head: Option<Vec<u8>>,
    changes: usize,
}

/// The file whose index entry changes.
struct File<'a> {
    dir: &'a Path,
    name: &'a str,
}

impl<'a> File<'a> {
    fn new(path: &'a Path) -> Result<Self, String> {
        let (dir, name) = (path.parent(), path.file_name().and_then(|n| n.to_str()));
        dir.zip(name)
            .map(|(dir, name)| Self { dir, name })
            .ok_or_else(|| NOT_IN_GIT.to_owned())
    }

    /// Its path from the top of the repository.
    fn full_name(&self) -> Result<Vec<u8>, String> {
        let args = ["rev-parse", "--show-prefix"];
        let mut name = git::read(self.dir, &args).ok_or(NOT_IN_GIT)?;
        if name.last() == Some(&b'\n') {
            name.pop();
        }
        name.extend(self.name.as_bytes());
        Ok(name)
    }

    /// The commit checked out, if there is one.
    fn head(&self) -> Option<Vec<u8>> {
        git::read(self.dir, &["rev-parse", "--verify", "--quiet", "HEAD"])
    }

    /// The values of the attributes `names`.
    fn attributes<const N: usize>(&self, names: [&str; N]) -> Result<[String; N], String> {
        let mut args = vec!["check-attr", "-z"];
        args.extend(names);
        args.extend(["--", self.name]);
        let listed = git::read(self.dir, &args).ok_or(NOT_IN_GIT)?;
        let listed = String::from_utf8_lossy(&listed);
        // `<path> NUL <attribute> NUL <value> NUL`, in the order asked.
        let mut values = listed.split('\0').skip(2).step_by(3);
        Ok(std::array::from_fn(|_| {
            values.next().unwrap_or_default().to_owned()
        }))
    }

    /// Fails when `git` would run a program for the new index, or when the
    /// index holds what a program made of the file.
    fn check(&self) -> Result<(), String> {
        // `core.hooksPath` stops the hooks of the hooks folder, but not
        // those the configuration of a newer `git` names.
        let config = git::read(self.dir, &["config", "--list", "-z"]).ok_or(NO_CONFIG)?;
        let config = String::from_utf8_lossy(&config);
        let mut settings = config.split('\0');
        if settings.any(|line| line.starts_with("hook.") && line.contains(INDEX_HOOK)) {
            return Err(format!(
                "Not staged: Git is set to run a program here ({INDEX_HOOK} hook)"
            ));
        }
        let values = self.attributes(REWRITING)?;
        for (name, value) in REWRITING.iter().zip(values) {
            if !matches!(&*value, "unspecified" | "unset") {
                return Err(format!(
                    "Git rewrites this file ({name}={value}): stage it with git add"
                ));
            }
        }
        Ok(())
    }

    /// Whether Git keeps the text of a new file with `\n` line breaks,
    /// whatever the file has.
    fn normalized(&self) -> Result<bool, String> {
        let [text, eol] = self.attributes(["text", "eol"])?;
        if text == "unset" {
            return Ok(false);
        }
        let auto = git::read(self.dir, &["config", "--get", "core.autocrlf"]);
        let auto = String::from_utf8_lossy(&auto.unwrap_or_default())
            .trim()
            .to_ascii_lowercase();
        let converts = matches!(&*auto, "true" | "input" | "yes" | "on" | "1");
        Ok(converts || text != "unspecified" || matches!(&*eol, "lf" | "crlf"))
    }

    /// Replaces the index entry `before` with `after`, if it is still there.
    fn swap(&self, before: Option<&Entry>, after: Option<&Entry>) -> Result<(), String> {
        let patch = patch(&self.full_name()?, before, after);
        let args = ["apply", "--cached", "--whitespace=nowarn", "-"];
        let applied = git::write(self.dir, &args, patch);
        applied
            .map(drop)
            .map_err(|why| format!("Git did not change its index: {why}"))
    }
}

/// A patch that swaps the whole object of the file at `name`. `git` checks
/// `before`, and takes `after` from the objects it already has.
fn patch(name: &[u8], before: Option<&Entry>, after: Option<&Entry>) -> Vec<u8> {
    use std::fmt::Write as _;

    let mut quoted = String::new();
    for byte in name {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(byte) {
            quoted.push(char::from(*byte));
        } else {
            let _ = write!(quoted, "\\{byte:03o}");
        }
    }
    let known = before.or(after).map_or("", |entry| &entry.object);
    let none = "0".repeat(known.len());
    let object = |entry: Option<&Entry>| entry.map_or(none.clone(), |e| e.object.clone());
    let mut out = format!("diff --git \"a/{quoted}\" \"b/{quoted}\"\n");
    match (before, after) {
        (None, Some(entry)) => {
            let _ = writeln!(out, "new file mode {}", entry.mode);
        }
        (Some(entry), None) => {
            let _ = writeln!(out, "deleted file mode {}", entry.mode);
        }
        _ => {}
    }
    let _ = write!(out, "index {}..{}", object(before), object(after));
    if let (Some(entry), Some(_)) = (before, after) {
        let _ = write!(out, " {}", entry.mode);
    }
    out.push_str("\nBinary files a and b differ\n");
    out.into_bytes()
}

/// The object `hash-object` made, after any warning it `said`.
fn object_name(said: &[u8]) -> Result<String, String> {
    let said = String::from_utf8_lossy(said);
    let name = said.lines().last().unwrap_or_default();
    let is_name = !name.is_empty() && name.bytes().all(|b| b.is_ascii_hexdigit());
    is_name.then(|| name.to_owned()).ok_or_else(|| {
        let first = said.lines().next().unwrap_or_default();
        format!("Git did not store the text: {first}")
    })
}

/// The mode a file new to Git gets.
fn new_mode(path: &Path) -> &'static str {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        const OWNER_RUNS: u32 = 0o100;
        let runs = |meta: std::fs::Metadata| meta.permissions().mode() & OWNER_RUNS != 0;
        if path.metadata().is_ok_and(runs) {
            return NEW_PROGRAM_MODE;
        }
    }
    let _ = (path, NEW_PROGRAM_MODE);
    NEW_FILE_MODE
}

/// `text` with `edits`, which are in order.
fn edited(text: &str, edits: Vec<(Range<usize>, String)>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new) in edits {
        out.push_str(&text[at..range.start]);
        out.push_str(&new);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// Stages what `pick` chooses of the changes between `shown`, what the index
/// held when they were drawn, and `text`, the buffer of the file at `path`.
pub(super) fn stage(
    path: &Path,
    shown: &Base,
    (text, ending): (&str, LineEnding),
    pick: GitPick,
) -> Result<Staged, String> {
    // The same file `base::read` looks at.
    let resolved = path.canonicalize();
    let path = resolved.as_deref().unwrap_or(path);
    let file = File::new(path)?;
    let (indexed, before) = match shown {
        Base::Nothing => return Err(NOT_IN_GIT.to_owned()),
        Base::Indexed { exact: false, .. } => return Err(NOT_UTF8.to_owned()),
        Base::Indexed { text, entry, .. } => (&**text, Some(entry.clone())),
        Base::Untracked => ("", None),
    };
    let chosen = picked(&changes(indexed, text), pick);
    // An empty file has no change to show, but can be new to Git.
    let new_and_empty = before.is_none() && text.is_empty();
    if chosen.is_empty() && !new_and_empty {
        return Err(NO_CHANGE.to_owned());
    }
    if base::read(path) != *shown {
        return Err(INDEX_CHANGED.to_owned());
    }
    file.check()?;
    let eol = match (only_break(indexed), ending) {
        (Some(eol), _) => Some(eol),
        (None, _) if file.normalized()? => Some("\n"),
        (None, LineEnding::CrLf) => Some("\r\n"),
        (None, LineEnding::Lf) => None,
    };
    let sides = chosen.iter().map(|c| (&c.indexed, &c.buffer));
    let staged = edited(indexed, edits(indexed, text, eol, sides));
    let head = file.head();
    let args = ["hash-object", "-w", "--stdin"];
    let said = git::write(file.dir, &args, staged.into_bytes())?;
    let after = Entry {
        mode: before
            .as_ref()
            .map_or_else(|| new_mode(path).to_owned(), |entry| entry.mode.clone()),
        object: object_name(&said)?,
    };
    file.swap(before.as_ref(), Some(&after))?;
    Ok(Staged {
        before,
        after,
        head,
        changes: chosen.len().max(1),
    })
}

/// Puts back what the index held for the file at `path` before the last of
/// `staged`, and forgets that one. Returns the message to show.
pub(super) fn undo(path: &Path, staged: &mut Vec<Staged>) -> Result<String, String> {
    let resolved = path.canonicalize();
    let path = resolved.as_deref().unwrap_or(path);
    let file = File::new(path)?;
    let last = staged.last().ok_or(NOTHING_TO_UNDO)?;
    if last.head != file.head() {
        staged.clear();
        return Err(COMMITTED.to_owned());
    }
    file.check()?;
    file.swap(Some(&last.after), last.before.as_ref())?;
    let undone = count_changes(last.changes);
    staged.pop();
    Ok(format!("{undone} no longer staged"))
}

impl Staged {
    /// The message to show.
    pub(super) fn message(&self) -> String {
        format!("{} staged", count_changes(self.changes))
    }
}
