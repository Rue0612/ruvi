//! What the active file defines (`gO`), after snacks.nvim's `lsp_symbols`. The
//! language server tells it, so the list opens when the answer comes.

use std::cmp::Reverse;
use std::ops::Range;
use std::path::PathBuf;

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_protocols::lsp::symbols::Symbol;
use ruvi_tui::ui::KeyHint;

use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use super::{Picker, SYMBOLS_COMMAND};
use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

const KEYS: &[KeyHint] = &[("Enter", "go"), ("Ctrl-n/p", "move"), ("Esc", "close")];
/// What each level inside another symbol is moved to the right by.
const INDENT: &str = "  ";
/// Blanks between a name and its detail, and between what holds it and its kind.
const GAP: &str = "  ";

impl Picker {
    /// Shows the picker over the `symbols` of the active buffer, from the one
    /// at the cursor.
    pub(crate) fn open_symbols(&mut self, editor: &EditorState, symbols: Vec<Symbol>) {
        let coming_back = self.coming_back.take();
        self.worker.cancel_grep();
        self.show(SYMBOLS_COMMAND, SymbolsSource::new(editor, symbols));
        self.refilter();
        self.selected = self.source_as().map_or(0, SymbolsSource::start);
        if let Some(last) = coming_back {
            self.restore(&last);
        }
    }
}

/// The symbols of a buffer, best match first.
pub(crate) struct SymbolsSource {
    buffer: BufferId,
    file: Option<PathBuf>,
    /// The cursor's row and byte column when the list opened.
    cursor: (usize, usize),
    symbols: Vec<Symbol>,
    ranker: Ranker,
    /// Indices into `symbols`, best match first.
    hits: Vec<usize>,
}

impl SymbolsSource {
    fn new(editor: &EditorState, symbols: Vec<Symbol>) -> Self {
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let CharIdx(cursor) = editor.cursor();
        let byte = rope.char_to_byte(cursor.min(rope.len_chars()));
        let row = rope.byte_to_line(byte);
        Self {
            buffer: editor.active_buffer_id(),
            file: buf.path().map(PathBuf::from),
            cursor: (row, byte - rope.line_to_byte(row)),
            hits: (0..symbols.len()).collect(),
            symbols,
            ranker: Ranker::of_lines(),
        }
    }

    /// Where the selection starts: the last symbol named before the cursor.
    fn start(&self) -> usize {
        let before = self
            .symbols
            .iter()
            .rposition(|s| (s.row, s.col) <= self.cursor);
        before.unwrap_or(0)
    }

    fn symbol(&self, index: usize) -> Option<&Symbol> {
        self.symbols.get(*self.hits.get(index)?)
    }
}

/// The whole list shows what is inside what by its indent. A search leaves rows
/// out, so there each one names what holds it.
fn row<'a>(symbol: &'a Symbol, query: &str, ranker: &mut Ranker) -> Row<'a> {
    let searching = !query.trim().is_empty();
    let mut spans = Vec::new();
    if !searching && symbol.depth > 0 {
        spans.push(Span::new(INDENT.repeat(symbol.depth), Role::Text));
    }
    let matched = ranker.match_positions(&symbol.name, query);
    let chars = symbol.name.char_indices().enumerate();
    spans.extend(chars.map(|(i, (at, ch))| {
        let role = match matched.binary_search(&i) {
            Ok(_) => Role::Match,
            Err(_) => Role::Text,
        };
        Span::new(&symbol.name[at..at + ch.len_utf8()], role)
    }));
    if !symbol.detail.is_empty() {
        spans.push(Span::new(GAP, Role::Text));
        spans.push(Span::new(symbol.detail.as_str(), Role::Muted));
    }
    let right = if searching && !symbol.container.is_empty() {
        format!("{}{GAP}{}", symbol.container, symbol.kind)
    } else {
        symbol.kind.to_owned()
    };
    Row {
        spans,
        right: Some(Span::new(right, Role::Muted)),
        ..Row::default()
    }
}

impl PickerSource for SymbolsSource {
    fn title(&self) -> &'static str {
        "Symbols"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.symbols.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, _query: &str) -> DisplayState {
        DisplayState::Ready
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        KEYS
    }

    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(i32, usize)> = self
            .symbols
            .iter()
            .enumerate()
            .filter_map(|(i, s)| ranker.score(&s.name, query).map(|score| (score, i)))
            .collect();
        // Ties keep the order of the file.
        scored.sort_by_key(|&(score, _)| Reverse(score));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>> {
        // Highlighting needs a ranker of its own: drawing only borrows.
        let mut ranker = Ranker::of_lines();
        range
            .filter_map(|index| self.symbol(index))
            .map(|symbol| row(symbol, query, &mut ranker))
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        let symbol = self.symbol(index)?;
        Some(HostRequest::GoToLine {
            buffer: self.buffer,
            row: symbol.row,
            col: symbol.col,
        })
    }

    fn previews(&self) -> bool {
        self.file.is_some()
    }

    fn preview(&self, index: usize) -> Option<Subject> {
        Some(Subject::File {
            path: self.file.clone()?,
            row: Some(self.symbol(index)?.row),
        })
    }
}

#[cfg(test)]
#[path = "picker_symbols_tests.rs"]
mod tests;
