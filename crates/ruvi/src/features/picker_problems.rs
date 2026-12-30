//! The problems of the open files (`<leader>sd`), after snacks.nvim's
//! `diagnostics`.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::editor::EditorState;
use ruvi_core::editor::diagnostics::LocatedDiagnostic;
use ruvi_tui::ui::KeyHint;

use super::recent::shown_path;
use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use super::{PROBLEMS_COMMAND, Picker};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

const KEYS: &[KeyHint] = &[
    ("Enter", "go"),
    ("Ctrl-n/p", "move"),
    ("Ctrl-t", "tree"),
    ("Esc", "close"),
];

impl Picker {
    /// Shows the picker over the problems of the open files.
    pub(crate) fn open_problems(&mut self, editor: &EditorState) {
        self.worker.cancel_grep();
        self.show(
            PROBLEMS_COMMAND,
            ProblemsSource::new(editor, &self.root, self.have_nerd_font),
        );
        self.refilter();
    }
}

struct Problem {
    path: PathBuf,
    /// 0-based row.
    row: usize,
    /// 0-based byte column.
    col: usize,
    severity: DiagnosticSeverity,
    /// The file and line, the message and its code, as shown and searched.
    text: String,
    /// Where the file's name ends and the message starts and ends in `text`.
    file_end: usize,
    message: Range<usize>,
}

impl Problem {
    /// `None` when its buffer has no file to go to.
    fn new(found: LocatedDiagnostic, editor: &EditorState, root: &Path) -> Option<Self> {
        let path = found.path?;
        let rope = editor.buffer(found.buffer)?.rope();
        let line = rope.get_line(found.line)?;
        let col = line.char_to_byte(found.col.min(line.len_chars()));
        let mut text = shown_path(&path, root);
        let file_end = text.len();
        let _ = write!(text, ":{}  ", found.line + 1);
        let start = text.len();
        text.push_str(found.message.lines().next().unwrap_or_default());
        let message = start..text.len();
        if let Some(code) = found.code {
            text.push_str("  ");
            text.push_str(&code);
        }
        Some(Self {
            path,
            row: found.line,
            col,
            severity: found.severity,
            text,
            file_end,
            message,
        })
    }

    fn role(&self, byte: usize) -> Role {
        if byte < self.file_end || self.message.contains(&byte) {
            Role::Text
        } else {
            Role::Muted
        }
    }
}

/// The problems, the active file's first and then the worst.
pub(crate) struct ProblemsSource {
    problems: Vec<Problem>,
    have_nerd_font: bool,
    ranker: Ranker,
    /// Indices into `problems`, best match first.
    hits: Vec<usize>,
}

impl ProblemsSource {
    pub(crate) fn new(editor: &EditorState, root: &Path, have_nerd_font: bool) -> Self {
        let active = editor.active_buffer().path().cloned();
        let mut problems: Vec<Problem> = editor
            .all_diagnostics()
            .into_iter()
            .filter_map(|found| Problem::new(found, editor, root))
            .collect();
        problems.sort_by(|a, b| {
            let key = |p: &Problem| (active.as_ref() != Some(&p.path), p.severity);
            let place = |p: &Problem| (p.row, p.col);
            key(a)
                .cmp(&key(b))
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| place(a).cmp(&place(b)))
        });
        Self {
            hits: (0..problems.len()).collect(),
            problems,
            have_nerd_font,
            ranker: Ranker::new(),
        }
    }

    fn problem(&self, index: usize) -> Option<&Problem> {
        self.problems.get(*self.hits.get(index)?)
    }

    fn row<'a>(&self, problem: &'a Problem, query: &str, ranker: &mut Ranker) -> Row<'a> {
        let mut spans = Vec::new();
        if self.have_nerd_font {
            let file = &problem.text[..problem.file_end];
            spans.push(Span::file_icon(file.rsplit('/').next().unwrap_or(file)));
        }
        let matched = ranker.match_positions(&problem.text, query);
        let chars = problem.text.char_indices().enumerate();
        spans.extend(chars.map(|(i, (at, ch))| {
            let role = match matched.binary_search(&i) {
                Ok(_) => Role::Match,
                Err(_) => problem.role(at),
            };
            Span::new(&problem.text[at..at + ch.len_utf8()], role)
        }));
        Row {
            severity: Some(problem.severity),
            spans,
            ..Row::default()
        }
    }
}

impl PickerSource for ProblemsSource {
    fn title(&self) -> &'static str {
        "Problems"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.problems.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        if self.problems.is_empty() {
            DisplayState::Empty("No problems in the open files")
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        KEYS
    }

    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(i32, usize)> = self
            .problems
            .iter()
            .enumerate()
            .filter_map(|(i, p)| ranker.score(&p.text, query).map(|score| (score, i)))
            .collect();
        // Ties keep the order of the list.
        scored.sort_by_key(|&(score, _)| Reverse(score));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::new();
        range
            .filter_map(|index| self.problem(index))
            .map(|problem| self.row(problem, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let problem = self.problem(index)?;
        Some(HostRequest::OpenFileAt {
            path: problem.path.clone(),
            row: problem.row,
            col: problem.col,
        })
    }

    fn previews(&self) -> bool {
        true
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        let problem = self.problem(index)?;
        Some(Subject::File {
            path: problem.path.clone(),
            row: Some(problem.row),
        })
    }

    fn reveal(&self, index: usize) -> Option<HostRequest> {
        let problem = self.problem(index)?;
        Some(HostRequest::RevealInTree(problem.path.clone()))
    }
}

#[cfg(test)]
#[path = "picker_problems_tests.rs"]
mod tests;
