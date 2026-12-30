//! Reads and colors the file of a preview, on a thread of its own
//! ([`LatestJob`]). While the system holds a read, the next files say that they
//! are late.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::sandbox::{NotRead, read_inside, real_path};
use ruvi_core::treesitter::{ColorSpan, GrammarRegistry, colors_of_text};

use super::{LATE, READ_LIMIT, Subject};
use crate::grep::MAX_FILE_BYTES;
use crate::help::resolve_help;
use crate::latest_job::LatestJob;

/// How long coloring may hold the text back, each for its two steps.
const COLOR_LIMIT: Duration = Duration::from_millis(40);
/// The help is written in Markdown.
const HELP_NAME: &str = "help.md";

const OUTSIDE: &str = "Not shown: it is outside the project";
const NOT_PLAIN: &str = "Not a plain file";
const TOO_LARGE: &str = "Larger than 1 MiB";
const NOT_TEXT: &str = "Not a text file";
const EMPTY: &str = "Empty file";
const FAILED: &str = "The file can't be read";
const NO_HELP: &str = "No help for it";

/// A file open in the editor.
pub(super) struct OpenFile {
    pub(super) path: PathBuf,
    /// The path without links, for one that is on the disk.
    pub(super) real: Option<PathBuf>,
    pub(super) text: Rope,
}

pub(super) struct Job {
    pub(super) root: PathBuf,
    pub(super) subject: Subject,
    pub(super) open: Vec<OpenFile>,
    pub(super) grammars: Option<Arc<GrammarRegistry>>,
}

pub(super) enum Answer {
    Text {
        text: Rope,
        colors: Vec<ColorSpan>,
        /// The line to show, when the subject doesn't say it.
        row: Option<usize>,
    },
    /// Why there is no text.
    Why(&'static str),
}

/// The reader of one preview.
pub(super) type Reader = LatestJob<Job, Answer>;

pub(super) fn reader(wake: Arc<dyn Fn() + Send + Sync>) -> Reader {
    LatestJob::new("ruvi-file-preview", answer, wake)
}

/// What to show for `job`; `None` once it is no longer `wanted`.
fn answer(job: &Job, wanted: &dyn Fn() -> bool) -> Option<Answer> {
    let (name, text, row) = match &job.subject {
        Subject::Help(tag) => match resolve_help(Some(tag)) {
            Ok(help) => {
                let text = Rope::from_str(help.topic.markdown);
                (Path::new(HELP_NAME), text, Some(help.line))
            }
            Err(_) => return Some(Answer::Why(NO_HELP)),
        },
        Subject::File { path, .. } => match text_of(job, path, wanted) {
            Ok(text) => (path.as_path(), text, None),
            Err(why) => return why.map(Answer::Why),
        },
    };
    if text.len_bytes() == 0 {
        return Some(Answer::Why(EMPTY));
    }
    if !wanted() {
        return None;
    }
    let colors = job.grammars.as_deref().map_or_else(Vec::new, |grammars| {
        colors_of_text(grammars, name, &text, COLOR_LIMIT)
    });
    Some(Answer::Text { text, colors, row })
}

/// The text of the file at `path`: the one in the editor when it is open, or
/// the one on the disk. The error is why there is none, or `None` when it is
/// no longer `wanted`.
fn text_of(
    job: &Job,
    path: &Path,
    wanted: &dyn Fn() -> bool,
) -> Result<Rope, Option<&'static str>> {
    if let Some(open) = job.open.iter().find(|open| open.path == path) {
        return Ok(open.text.clone());
    }
    let started = Instant::now();
    let real = real_path(path);
    let same = |open: &&OpenFile| open.real.as_ref() == Some(&real);
    if let Some(open) = job.open.iter().find(same) {
        return Ok(open.text.clone());
    }
    let go_on = || wanted() && started.elapsed() < READ_LIMIT;
    let bytes = read_inside(&job.root, path, MAX_FILE_BYTES, &go_on).map_err(|err| match err {
        NotRead::Outside => Some(OUTSIDE),
        NotRead::NotPlain => Some(NOT_PLAIN),
        NotRead::TooLarge => Some(TOO_LARGE),
        NotRead::Stopped => wanted().then_some(LATE),
        NotRead::Io(_) => Some(FAILED),
    })?;
    if bytes.contains(&0) {
        return Err(Some(NOT_TEXT));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| Some(NOT_TEXT))?;
    // The mark some editors put first is no part of the text.
    Ok(Rope::from_str(
        text.strip_prefix('\u{feff}').unwrap_or(text),
    ))
}
