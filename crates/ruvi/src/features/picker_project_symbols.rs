//! What the whole project defines (`gW`), after snacks.nvim's
//! `lsp_workspace_symbols`. The language server searches, so the host takes
//! each text from here ([`Picker::next_symbol_search`]) and brings the answer.

use std::cmp::Reverse;
use std::ops::Range;
use std::path::PathBuf;

use ruvi_protocols::lsp::project_symbols::{FindReply, FoundSymbol};
use ruvi_tui::ui::KeyHint;

use super::recent::shown_path;
use super::source::{DisplayState, PickerSource, Role, Row, Span};
use super::{PROJECT_SYMBOLS_COMMAND, Picker};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

const KEYS: &[KeyHint] = &[
    ("Enter", "go"),
    ("Ctrl-n/p", "move"),
    ("Ctrl-t", "tree"),
    ("Esc", "close"),
];
/// What rust-analyzer reads after a name: `#` also finds functions, and `*`
/// also looks in libraries. They are no part of the name.
const MARKS: [char; 2] = ['#', '*'];

/// Widest file and line shown. Of a longer one the end shows.
const MAX_PLACE_CHARS: usize = 40;

impl Picker {
    /// Shows the picker over the project's symbols, which it has none of until
    /// a text is typed.
    pub(crate) fn open_project_symbols(&mut self) {
        self.worker.cancel_grep();
        let source = ProjectSymbolsSource::new(self.root.clone(), self.have_nerd_font);
        self.show(PROJECT_SYMBOLS_COMMAND, source);
        self.refilter();
    }

    /// The text to ask the language server about now, once.
    pub(crate) fn next_symbol_search(&mut self) -> Option<String> {
        self.source_as_mut::<ProjectSymbolsSource>()?.next_search()
    }

    /// Takes the answer to a text that was asked. Returns what to tell the user.
    pub(crate) fn answer_symbols(&mut self, reply: FindReply) -> Option<String> {
        let source = self.source_as_mut::<ProjectSymbolsSource>()?;
        let answered = source.answer(reply)?;
        self.select_first();
        answered.err()
    }
}

/// The symbols that the server found, best match first.
pub(crate) struct ProjectSymbolsSource {
    root: PathBuf,
    have_nerd_font: bool,
    query: String,
    /// The text the server is searching.
    asked: Option<String>,
    /// The text `found` is for.
    answered: Option<String>,
    found: Vec<FoundSymbol>,
    ranker: Ranker,
    /// Indices into `found`, best match first.
    hits: Vec<usize>,
}

/// The part of `query` that names a symbol.
fn name_in(query: &str) -> &str {
    query.trim_end_matches(MARKS)
}

/// `file:line`, cut at its start when long.
fn place(file: &str, row: usize) -> String {
    let whole = format!("{file}:{}", row + 1);
    let chars = whole.chars().count();
    if chars <= MAX_PLACE_CHARS {
        return whole;
    }
    let end = whole.chars().skip(chars + 1 - MAX_PLACE_CHARS);
    std::iter::once('…').chain(end).collect()
}

impl ProjectSymbolsSource {
    fn new(root: PathBuf, have_nerd_font: bool) -> Self {
        Self {
            root,
            have_nerd_font,
            query: String::new(),
            asked: None,
            answered: None,
            found: Vec::new(),
            ranker: Ranker::of_lines(),
            hits: Vec::new(),
        }
    }

    /// One text at a time: while the server searches, only the newest waits.
    fn next_search(&mut self) -> Option<String> {
        let known = self.answered.as_ref() == Some(&self.query);
        if known || name_in(&self.query).is_empty() || self.asked.is_some() {
            return None;
        }
        self.asked = Some(self.query.clone());
        self.asked.clone()
    }

    /// `None` when nothing here asked for `reply`.
    fn answer(&mut self, reply: FindReply) -> Option<Result<(), String>> {
        self.asked.take_if(|asked| *asked == reply.query)?;
        self.answered = Some(reply.query);
        let answered = match reply.found {
            Ok(found) => {
                self.found = found;
                Ok(())
            }
            Err(why) => {
                self.found.clear();
                Err(why)
            }
        };
        self.rank();
        Some(answered)
    }

    /// Sorts the symbols by how well they match. Of an answer to this very
    /// text all stay, as the server decides what matches. Of an older one only
    /// what still matches does, until the new answer comes.
    fn rank(&mut self) {
        let name = name_in(&self.query);
        let all = self.answered.as_ref() == Some(&self.query);
        let ranker = &mut self.ranker;
        let mut scored: Vec<(Option<i32>, usize)> = self
            .found
            .iter()
            .enumerate()
            .map(|(i, found)| (ranker.score(&found.symbol.name, name), i))
            .filter(|(score, _)| !name.is_empty() && (all || score.is_some()))
            .collect();
        // Ties keep the server's order.
        scored.sort_by_key(|&(score, _)| Reverse(score));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn symbol(&self, index: usize) -> Option<&FoundSymbol> {
        self.found.get(*self.hits.get(index)?)
    }

    fn row<'a>(&self, found: &'a FoundSymbol, query: &str, ranker: &mut Ranker) -> Row<'a> {
        let symbol = &found.symbol;
        let file = shown_path(&found.path, &self.root);
        let mut spans = Vec::new();
        if self.have_nerd_font {
            spans.push(Span::file_icon(file.rsplit('/').next().unwrap_or(&file)));
        }
        let matched = ranker.match_positions(&symbol.name, name_in(query));
        let chars = symbol.name.char_indices().enumerate();
        spans.extend(chars.map(|(i, (at, ch))| {
            let role = match matched.binary_search(&i) {
                Ok(_) => Role::Match,
                Err(_) => Role::Text,
            };
            Span::new(&symbol.name[at..at + ch.len_utf8()], role)
        }));
        let about = if symbol.container.is_empty() {
            format!("  {}", symbol.kind)
        } else {
            format!("  {} in {}", symbol.kind, symbol.container)
        };
        spans.push(Span::new(about, Role::Muted));
        Row {
            spans,
            right: Some(Span::new(place(&file, symbol.row), Role::Muted)),
            ..Row::default()
        }
    }
}

impl PickerSource for ProjectSymbolsSource {
    fn title(&self) -> &'static str {
        "Project symbols"
    }

    fn count(&self) -> String {
        if self.asked.is_some() {
            "searching...".to_owned()
        } else if name_in(&self.query).is_empty() {
            String::new()
        } else {
            self.hits.len().to_string()
        }
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        if name_in(query).is_empty() {
            DisplayState::Empty("Type part of a name")
        } else if self.answered.as_deref() == Some(query) {
            DisplayState::Ready
        } else {
            DisplayState::Searching
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        KEYS
    }

    fn filter(&mut self, query: &str) {
        query.clone_into(&mut self.query);
        self.rank();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::of_lines();
        range
            .filter_map(|index| self.symbol(index))
            .map(|found| self.row(found, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let FoundSymbol { path, symbol } = self.symbol(index)?;
        Some(HostRequest::OpenFileAt {
            path: path.clone(),
            row: symbol.row,
            col: symbol.col,
        })
    }

    fn previews(&self) -> bool {
        true
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        let FoundSymbol { path, symbol } = self.symbol(index)?;
        Some(Subject::File {
            path: path.clone(),
            row: Some(symbol.row),
        })
    }

    fn reveal(&self, index: usize) -> Option<HostRequest> {
        let found = self.symbol(index)?;
        Some(HostRequest::RevealInTree(found.path.clone()))
    }
}

#[cfg(test)]
#[path = "picker_project_symbols_tests.rs"]
mod tests;
