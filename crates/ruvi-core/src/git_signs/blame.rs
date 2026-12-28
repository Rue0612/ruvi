//! Who last changed each line of a buffer (`git blame`).
//!
//! Git blames the last commit, never the file on disk: blaming a file there
//! runs the filters the repository names. The lines are then matched with the
//! buffer here, so those that differ from the last commit have no author.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{git, with_unix_breaks};
use crate::diff::{compute_hunks, diff_line_count};
use crate::visible_text::visible_text;

/// The characters of a commit's name that are shown.
const SHORT_ID: usize = 8;
/// The longest author or summary kept, in characters.
const MAX_FIELD: usize = 200;
/// Told for a line that no commit has.
pub(crate) const NOT_COMMITTED: &str = "Not committed yet";
/// Told when the file has no history to read.
const NO_HISTORY: &str = "No Git history for this file";

/// One commit, as blame shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameCommit {
    /// The start of its name.
    pub id: String,
    /// Who wrote it.
    pub author: String,
    /// When, in seconds since 1970.
    pub time: u64,
    /// The first line of its message.
    pub summary: String,
}

/// The blame of the file in the last commit.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HeadBlame {
    /// The file's text there.
    text: String,
    /// The commit of each of its lines.
    lines: Vec<Option<usize>>,
    commits: Arc<[BlameCommit]>,
}

/// The blame of a buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blame {
    rows: Vec<Option<usize>>,
    commits: Arc<[BlameCommit]>,
}

impl Blame {
    /// The commit that last changed `row`; `None` for a line not committed.
    #[must_use]
    pub fn commit(&self, row: usize) -> Option<&BlameCommit> {
        let commit = (*self.rows.get(row)?)?;
        self.commits.get(commit)
    }
}

impl HeadBlame {
    /// Reads the history of the file at `path` in the last commit.
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let resolved = path.canonicalize();
        let path = resolved.as_deref().unwrap_or(path);
        let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
        else {
            return Err(NO_HISTORY.to_owned());
        };
        let Some(text) = head_text(dir, name) else {
            return Err(NO_HISTORY.to_owned());
        };
        let args = [
            "blame",
            "--no-textconv",
            "--incremental",
            "HEAD",
            "--",
            name,
        ];
        let said = git::read(dir, &args).ok_or_else(|| "git blame failed".to_owned())?;
        let lines = diff_line_count(&with_unix_breaks(&text));
        Ok(parse(&String::from_utf8_lossy(&said), text, lines))
    }

    /// The blame of a buffer holding `text`.
    pub(crate) fn of(&self, text: &str) -> Blame {
        let new = with_unix_breaks(text);
        let mut rows = Vec::with_capacity(diff_line_count(&new));
        let mut old = 0;
        for hunk in compute_hunks(&with_unix_breaks(&self.text), &new) {
            while rows.len() < hunk.new_start {
                rows.push(self.lines.get(old).copied().flatten());
                old += 1;
            }
            rows.extend(std::iter::repeat_n(None, hunk.new_count));
            old = hunk.old_start + hunk.old_count;
        }
        while rows.len() < diff_line_count(&new) {
            rows.push(self.lines.get(old).copied().flatten());
            old += 1;
        }
        Blame {
            rows,
            commits: Arc::clone(&self.commits),
        }
    }
}

/// The text of `name` in `dir` as the last commit has it.
pub(super) fn head_text(dir: &Path, name: &str) -> Option<String> {
    let object = format!("HEAD:./{name}");
    let blob = git::read(dir, &["cat-file", "blob", &object])?;
    Some(String::from_utf8_lossy(&blob).into_owned())
}

/// Reads what `git blame --incremental` printed: for each group of lines a
/// `<commit> <line there> <line here> <count>`, then, the first time, what
/// is known of the commit, and last a `filename`.
fn parse(said: &str, text: String, count: usize) -> HeadBlame {
    let mut commits: Vec<BlameCommit> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    let mut lines = vec![None; count];
    let mut current = None;
    for line in said.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let Some(at) = current else {
            let mut numbers = value.split(' ').skip(1).map(str::parse::<usize>);
            let (Some(Ok(first)), Some(Ok(group))) = (numbers.next(), numbers.next()) else {
                continue;
            };
            let at = *known.entry(key).or_insert_with(|| {
                let id = key.chars().take(SHORT_ID).collect();
                commits.push(BlameCommit {
                    id,
                    ..BlameCommit::default()
                });
                commits.len() - 1
            });
            let start = first.saturating_sub(1).min(count);
            let end = start.saturating_add(group).min(count);
            lines[start..end].fill(Some(at));
            current = Some(at);
            continue;
        };
        match key {
            "author" => commits[at].author = field(value),
            "author-time" => commits[at].time = value.parse().unwrap_or_default(),
            "summary" => commits[at].summary = field(value),
            "filename" => current = None,
            _ => {}
        }
    }
    HeadBlame {
        text,
        lines,
        commits: commits.into(),
    }
}

/// Text from a commit, safe to draw.
fn field(value: &str) -> String {
    let short: String = value.chars().take(MAX_FIELD).collect();
    visible_text(&short).into_owned()
}

/// "3 days ago", for a time in seconds since 1970.
#[must_use]
pub fn ago(time: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    age(now.map_or(0, |now| now.as_secs()).saturating_sub(time))
}

fn age(seconds: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const MONTH: u64 = 30 * DAY;
    const YEAR: u64 = 365 * DAY;
    let units = [
        (YEAR, "year"),
        (MONTH, "month"),
        (DAY, "day"),
        (HOUR, "hour"),
        (MINUTE, "minute"),
    ];
    let Some((size, unit)) = units.into_iter().find(|(size, _)| seconds >= *size) else {
        return "just now".to_owned();
    };
    let count = seconds / size;
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}
