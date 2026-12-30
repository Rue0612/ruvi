//! The preview beside or under a list: the text of the file selected in it,
//! read only because the selection got there (decision 0103).
//!
//! The owner calls [`FilePreview::show`] at every tick with what is selected
//! and [`FilePreview::draw`] with the area it goes in. The reading is in
//! [`mod@reader`], on a thread of its own: neither call waits for a file.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::editor::EditorState;
use ruvi_core::file_lines::line_count;
use ruvi_core::layout::Rect;
use ruvi_core::treesitter::ColorSpan;
use ruvi_tui::ui::{
    CellGrid, FileText, MouseEvent, UiTheme, draw_file_text, draw_no_file_text, fill_file_text,
};

use self::reader::{Answer, Job, OpenFile, Reader, reader};

#[path = "file_preview_reader.rs"]
mod reader;

/// How long the last text stays while the next one is read, so that moving
/// through a list doesn't flash.
const KEEP_OLD: Duration = Duration::from_millis(100);
/// How long a file may take to be read.
const READ_LIMIT: Duration = Duration::from_secs(2);
const LATE: &str = "The file takes too long to read";
/// The line to show starts this far down the area: one part in so many.
const ABOVE_ROW: usize = 3;

/// What is selected in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A file, and the line to show, from 0.
    File { path: PathBuf, row: Option<usize> },
    /// A tag of `:help`.
    Help(String),
}

impl Subject {
    /// Whether both are parts of one file.
    fn same_file(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File { path: a, .. }, Self::File { path: b, .. }) => a == b,
            _ => self == other,
        }
    }

    const fn row(&self) -> Option<usize> {
        match self {
            Self::File { row, .. } => *row,
            Self::Help(_) => None,
        }
    }
}

/// How far the reading of the selected file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Done,
    /// Not long enough to take the last text away.
    Started,
    Reading,
    Late,
}

struct Text {
    rope: Rope,
    colors: Vec<ColorSpan>,
    row: Option<usize>,
}

/// What the area holds.
enum Shown {
    Nothing,
    Text(Text),
    Why(&'static str),
}

pub(crate) struct FilePreview {
    reader: Reader,
    subject: Option<Subject>,
    shown: Shown,
    /// When the file that is being read was asked for.
    asked: Option<Instant>,
    /// The stage at the last tick.
    stage: Stage,
    tabstop: usize,
    /// The first line shown; `None` until a draw finds it from the row.
    top: Cell<Option<usize>>,
    /// Where the text was last drawn.
    area: Cell<Option<Rect>>,
}

impl FilePreview {
    /// An empty preview. `wake` asks the event loop for a tick.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            reader: reader(wake),
            subject: None,
            shown: Shown::Nothing,
            asked: None,
            stage: Stage::Done,
            tabstop: 1,
            top: Cell::new(None),
            area: Cell::new(None),
        }
    }

    /// Takes what is selected now, for a list of the folder `root`, and any
    /// text that arrived. Returns whether the screen changed.
    pub(crate) fn show(
        &mut self,
        root: &Path,
        subject: Option<Subject>,
        editor: &EditorState,
        now: Instant,
    ) -> bool {
        let mut changed = false;
        if subject != self.subject {
            self.select(root, subject, editor, now);
            changed = true;
        }
        if let Some(answer) = self.reader.take()
            && self.asked.take().is_some()
        {
            self.shown = match answer {
                Answer::Why(why) => Shown::Why(why),
                Answer::Text { text, colors, row } => Shown::Text(Text {
                    rope: text,
                    colors,
                    row: row.or_else(|| self.subject.as_ref()?.row()),
                }),
            };
            self.top.set(None);
            changed = true;
        }
        let stage = self.stage_at(now);
        changed |= stage != self.stage;
        self.stage = stage;
        changed
    }

    fn select(
        &mut self,
        root: &Path,
        subject: Option<Subject>,
        editor: &EditorState,
        now: Instant,
    ) {
        let last = std::mem::replace(&mut self.subject, subject);
        let Some(subject) = &self.subject else {
            self.clear();
            return;
        };
        if last.is_some_and(|last| last.same_file(subject)) {
            // Another line of the same file: nothing to read again.
            if let Shown::Text(shown) = &mut self.shown
                && self.asked.is_none()
            {
                shown.row = subject.row();
                self.top.set(None);
            }
            return;
        }
        self.tabstop = usize::from(editor.active_window().options.tabstop);
        self.asked = Some(now);
        self.reader.ask(Job {
            root: root.to_path_buf(),
            subject: subject.clone(),
            open: open_files(editor),
            grammars: editor.grammar_registry().cloned(),
        });
    }

    /// Forgets the text and whatever is being read.
    pub(crate) fn clear(&mut self) {
        self.reader.cancel();
        self.subject = None;
        self.shown = Shown::Nothing;
        self.asked = None;
        self.stage = Stage::Done;
        self.area.set(None);
    }

    /// Says that the text isn't drawn, so the wheel is never for it.
    pub(crate) fn not_drawn(&self) {
        self.area.set(None);
    }

    fn stage_at(&self, now: Instant) -> Stage {
        let Some(asked) = self.asked else {
            return Stage::Done;
        };
        let waited = now.saturating_duration_since(asked);
        if waited < KEEP_OLD {
            Stage::Started
        } else if waited < READ_LIMIT {
            Stage::Reading
        } else {
            Stage::Late
        }
    }

    /// The time until [`Self::show`] has something else to say about a file
    /// that is still being read.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        let asked = self.asked?;
        [KEEP_OLD, READ_LIMIT]
            .into_iter()
            .map(|limit| (asked + limit).saturating_duration_since(now))
            .find(|left| !left.is_zero())
    }

    /// Draws the text over `area`, or why there is none.
    pub(crate) fn draw(&self, grid: &mut CellGrid, area: Rect, theme: &UiTheme) {
        self.area.set(Some(area));
        match (self.stage, &self.shown) {
            (Stage::Late, _) => draw_no_file_text(grid, area, LATE, theme),
            (Stage::Reading, _) | (_, Shown::Nothing) => fill_file_text(grid, area, theme),
            (_, Shown::Why(why)) => draw_no_file_text(grid, area, why, theme),
            (_, Shown::Text(shown)) => {
                let top = self.top_of(shown, usize::from(area.height));
                self.top.set(Some(top));
                let file = FileText {
                    text: &shown.rope,
                    colors: &shown.colors,
                    top,
                    marked: shown.row,
                    tabstop: self.tabstop,
                };
                draw_file_text(grid, area, &file, theme);
            }
        }
    }

    /// The first line to show, with no more empty rows than needed.
    fn top_of(&self, shown: &Text, rows: usize) -> usize {
        let from_row = || shown.row.unwrap_or(0).saturating_sub(rows / ABOVE_ROW);
        let last = line_count(&shown.rope).saturating_sub(rows);
        self.top.get().unwrap_or_else(from_row).min(last)
    }

    /// Moves the text by `lines` when `mouse` is over it. `false` leaves the
    /// wheel to the list.
    pub(crate) fn wheel(&self, mouse: MouseEvent, lines: isize) -> bool {
        let over = self.area.get().is_some_and(|area| {
            let row = mouse.row.checked_sub(area.row);
            let col = mouse.column.checked_sub(area.col);
            row.is_some_and(|row| row < area.height) && col.is_some_and(|col| col < area.width)
        });
        if over && let Some(top) = self.top.get() {
            self.top.set(Some(top.saturating_add_signed(lines)));
        }
        over
    }

    /// Waits until the selected file is read.
    #[cfg(test)]
    pub(crate) fn wait_read(&self) {
        self.reader.wait_idle();
    }
}

/// The open files, whose text is the one to show: it may not be saved yet.
fn open_files(editor: &EditorState) -> Vec<OpenFile> {
    let buffers = editor.buffer_ids().filter_map(|id| editor.buffer(id));
    buffers
        .filter_map(|buffer| {
            Some(OpenFile {
                path: buffer.path()?.clone(),
                real: buffer.real_path().map(Path::to_path_buf),
                text: buffer.rope().clone(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "file_preview_tests.rs"]
mod tests;
