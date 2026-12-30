//! The lines of the active buffer (`<leader>/`), after snacks.nvim's `lines`.

use std::num::NonZero;
use std::ops::Range;
use std::path::PathBuf;
use std::thread;

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_tui::ui::KeyHint;

use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

const KEYS: &[KeyHint] = &[("Enter", "go"), ("Ctrl-n/p", "move"), ("Esc", "close")];
/// Characters of a line that are searched, after its indent.
const MAX_LINE_CHARS: usize = 1000;

/// Fewest lines worth a thread of their own.
const LINES_PER_THREAD: usize = 10_000;

struct Line {
    /// 0-based row.
    row: usize,
    /// Bytes of its indent.
    indent: usize,
    /// The text after the indent.
    text: String,
}

/// The lines of a buffer that aren't blank, best match first.
pub(crate) struct LinesSource {
    buffer: BufferId,
    file: Option<PathBuf>,
    /// The cursor's row when the list opened.
    cursor_row: usize,
    lines: Vec<Line>,
    /// Indices into `lines`, best match first.
    hits: Vec<usize>,
    /// What `hits` is for.
    query: String,
}

impl LinesSource {
    pub(crate) fn new(editor: &EditorState) -> Self {
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let lines: Vec<Line> = rope
            .lines()
            .enumerate()
            .filter_map(|(row, line)| {
                let blanks = line.chars().take_while(|c| c.is_whitespace());
                let indent: usize = blanks.map(char::len_utf8).sum();
                let text = line.byte_slice(indent..).chars().take(MAX_LINE_CHARS);
                let text = text.collect::<String>().trim_end().to_owned();
                (!text.is_empty()).then_some(Line { row, indent, text })
            })
            .collect();
        let CharIdx(cursor) = editor.cursor();
        Self {
            buffer: editor.active_buffer_id(),
            file: buf.path().map(PathBuf::from),
            cursor_row: rope.char_to_line(cursor.min(rope.len_chars())),
            hits: (0..lines.len()).collect(),
            lines,
            query: String::new(),
        }
    }

    /// Where the selection starts: the cursor's line, or the one above it with
    /// text.
    pub(crate) fn start(&self) -> usize {
        let above = self.lines.partition_point(|l| l.row <= self.cursor_row);
        above.saturating_sub(1)
    }

    fn line(&self, index: usize) -> Option<&Line> {
        self.lines.get(*self.hits.get(index)?)
    }

    fn row<'a>(&self, line: &'a Line, query: &str, ranker: &mut Ranker) -> Row<'a> {
        let digits = self
            .lines
            .last()
            .map_or(1, |l| (l.row + 1).to_string().len());
        let mut spans = vec![Span::new(
            format!("{:>digits$}  ", line.row + 1),
            Role::Muted,
        )];
        let matched = ranker.match_positions(&line.text, query);
        spans.extend(line.text.char_indices().enumerate().map(|(i, (at, ch))| {
            let role = match matched.binary_search(&i) {
                Ok(_) => Role::Match,
                Err(_) => Role::Text,
            };
            Span::new(&line.text[at..at + ch.len_utf8()], role)
        }));
        Row {
            spans,
            ..Row::default()
        }
    }
}

/// The score of each line in `hits` that matches `query`. A huge file is
/// divided among threads, so that typing stays smooth.
fn score(lines: &[Line], hits: &[usize], query: &str) -> Vec<(i32, usize)> {
    let part = |hits: &[usize]| -> Vec<(i32, usize)> {
        let mut ranker = Ranker::of_lines();
        let scored = hits.iter().filter_map(|&i| {
            let score = ranker.score(&lines[i].text, query)?;
            Some((score, i))
        });
        scored.collect()
    };
    if hits.len() <= LINES_PER_THREAD {
        return part(hits);
    }
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    let size = hits.len().div_ceil(threads).max(LINES_PER_THREAD);
    thread::scope(|scope| {
        let parts: Vec<_> = hits
            .chunks(size)
            .map(|hits| scope.spawn(move || part(hits)))
            .collect();
        let joined = parts.into_iter().filter_map(|part| part.join().ok());
        joined.flatten().collect()
    })
}

impl PickerSource for LinesSource {
    fn title(&self) -> &'static str {
        "Lines"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.lines.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        if self.lines.is_empty() {
            DisplayState::Empty("This file has no text")
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        KEYS
    }

    fn filter(&mut self, query: &str) {
        // A longer text only matches where the shorter one did.
        if !query.starts_with(&self.query) || self.query.is_empty() {
            self.hits = (0..self.lines.len()).collect();
        }
        query.clone_into(&mut self.query);
        if query.trim().is_empty() {
            return;
        }
        let mut scored = score(&self.lines, &self.hits, query);
        // Ties keep the order of the file.
        scored.sort_unstable_by_key(|&(score, i)| (std::cmp::Reverse(score), i));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::of_lines();
        range
            .filter_map(|index| self.line(index))
            .map(|line| self.row(line, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let line = self.line(index)?;
        let matched = Ranker::of_lines().match_positions(&line.text, &self.query);
        let first = matched.first().copied().unwrap_or(0);
        let before = line.text.chars().take(first).map(char::len_utf8);
        Some(HostRequest::GoToLine {
            buffer: self.buffer,
            row: line.row,
            col: line.indent + before.sum::<usize>(),
        })
    }

    fn previews(&self) -> bool {
        self.file.is_some()
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        Some(Subject::File {
            path: self.file.clone()?,
            row: Some(self.line(index)?.row),
        })
    }
}

#[cfg(test)]
#[path = "picker_lines_tests.rs"]
mod tests;
