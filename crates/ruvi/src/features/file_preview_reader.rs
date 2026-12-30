//! Reads and colors the file of a preview, on a thread that starts with the
//! first one. Only the file asked for last matters: a new one takes the place
//! of the one that waits, and stops the one that is being read.
//!
//! A read that the system holds, such as on a network folder that is gone,
//! can't be stopped. It holds this thread only: the next files wait and say
//! that they are late, and leaving Ruvi doesn't wait for it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::sandbox::{NotRead, read_inside, real_path};
use ruvi_core::treesitter::{ColorSpan, GrammarRegistry, colors_of_text};

use super::{LATE, READ_LIMIT, Subject};
use crate::grep::MAX_FILE_BYTES;
use crate::help::resolve_help;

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

#[derive(Default)]
struct Desk {
    job: Option<(u64, Job)>,
    answer: Option<(u64, Answer)>,
    busy: bool,
    closed: bool,
}

struct Shared {
    desk: Mutex<Desk>,
    changed: Condvar,
    /// Number of the job asked for last.
    latest: AtomicU64,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sleep<'a>(&self, desk: MutexGuard<'a, Desk>) -> MutexGuard<'a, Desk> {
        let woken = self.changed.wait(desk);
        woken.unwrap_or_else(PoisonError::into_inner)
    }

    fn is_latest(&self, number: u64) -> bool {
        self.latest.load(Ordering::Acquire) == number
    }
}

pub(super) struct Reader {
    shared: Arc<Shared>,
    started: bool,
}

impl Reader {
    pub(super) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Shared {
            desk: Mutex::default(),
            changed: Condvar::new(),
            latest: AtomicU64::new(0),
            wake,
        };
        Self {
            shared: Arc::new(shared),
            started: false,
        }
    }

    /// Reads `job` next, instead of any other.
    pub(super) fn ask(&mut self, job: Job) {
        let number = self.shared.latest.fetch_add(1, Ordering::AcqRel) + 1;
        {
            let mut desk = self.shared.desk();
            desk.job = Some((number, job));
            desk.answer = None;
        }
        self.shared.changed.notify_all();
        if !self.started {
            self.start();
        }
    }

    fn start(&mut self) {
        let shared = Arc::clone(&self.shared);
        let thread = thread::Builder::new().name("ruvi-file-preview".to_owned());
        // Without a thread the file is late, and the next one tries again.
        self.started = thread.spawn(move || work(&shared)).is_ok();
    }

    /// One that answers nothing until [`Self::let_go`], as if the system held
    /// each read.
    #[cfg(test)]
    pub(super) fn held(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut reader = Self::new(wake);
        reader.started = true;
        reader
    }

    #[cfg(test)]
    pub(super) fn let_go(&mut self) {
        self.start();
    }

    /// Reads nothing until the next [`Self::ask`].
    pub(super) fn cancel(&self) {
        self.shared.latest.fetch_add(1, Ordering::AcqRel);
        let mut desk = self.shared.desk();
        desk.job = None;
        desk.answer = None;
    }

    /// The answer to the last [`Self::ask`], once.
    pub(super) fn take(&self) -> Option<Answer> {
        let (number, answer) = self.shared.desk().answer.take()?;
        self.shared.is_latest(number).then_some(answer)
    }

    #[cfg(test)]
    pub(super) fn wait_idle(&self) {
        let mut desk = self.shared.desk();
        while desk.busy || desk.job.is_some() {
            desk = self.shared.sleep(desk);
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.cancel();
        self.shared.desk().closed = true;
        self.shared.changed.notify_all();
    }
}

fn work(shared: &Shared) {
    let mut desk = shared.desk();
    while !desk.closed {
        let Some((number, job)) = desk.job.take() else {
            desk = shared.sleep(desk);
            continue;
        };
        desk.busy = true;
        drop(desk);
        let answer = answer(&job, &|| shared.is_latest(number));
        desk = shared.desk();
        if let Some(answer) = answer.filter(|_| shared.is_latest(number)) {
            desk.answer = Some((number, answer));
            drop(desk);
            (shared.wake)();
            desk = shared.desk();
        }
        desk.busy = false;
        shared.changed.notify_all();
    }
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
