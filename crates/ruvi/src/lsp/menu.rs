//! The completion menu: which entries match what is typed and which one is
//! selected. Pure data; [`super::sync_completion`] feeds it and applies the
//! chosen entry, and the editor draws [`CompletionMenu::snapshot`].

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::editor::{BufferId, CursorFloatSnapshot};
use ruvi_protocols::lsp::PositionEncoding;
use ruvi_protocols::lsp::completion::CompletionEntry;
use ruvi_protocols::lsp::lsp_types::CompletionItemKind;

use crate::file_index::Ranker;

/// Longest menu line, in characters (the label, then the detail).
const LINE_CHARS: usize = 60;

/// Title of the menu's border.
const TITLE: &str = "Completion";

/// What the menu shows for an entry of `kind`: three characters.
fn kind_tag(kind: Option<CompletionItemKind>) -> &'static str {
    match kind {
        Some(CompletionItemKind::METHOD | CompletionItemKind::FUNCTION) => "fn ",
        Some(CompletionItemKind::CONSTRUCTOR) => "new",
        Some(CompletionItemKind::FIELD | CompletionItemKind::PROPERTY) => "fld",
        Some(CompletionItemKind::VARIABLE) => "var",
        Some(CompletionItemKind::CLASS) => "cls",
        Some(CompletionItemKind::INTERFACE) => "ifc",
        Some(CompletionItemKind::STRUCT) => "str",
        Some(CompletionItemKind::ENUM) => "enm",
        Some(CompletionItemKind::ENUM_MEMBER) => "var",
        Some(CompletionItemKind::MODULE) => "mod",
        Some(CompletionItemKind::KEYWORD) => "kw ",
        Some(CompletionItemKind::SNIPPET) => "snp",
        Some(CompletionItemKind::CONSTANT) => "cst",
        Some(CompletionItemKind::FILE | CompletionItemKind::FOLDER) => "fil",
        Some(CompletionItemKind::TYPE_PARAMETER) => "typ",
        _ => "   ",
    }
}

/// The entries a server offered at one place, and how they are shown.
#[derive(Debug)]
pub struct CompletionMenu {
    entries: Vec<CompletionEntry>,
    /// How the server counts columns (needed to accept an entry).
    pub encoding: PositionEncoding,
    /// The server wants to be asked again as the word grows.
    pub incomplete: bool,
    /// Where the word being completed starts.
    pub anchor: CharIdx,
    /// The buffer the menu belongs to.
    pub buffer: BufferId,
    /// Indices into `entries` that match the typed word, best first.
    shown: Vec<usize>,
    /// Position in `shown` of the selected entry.
    selected: usize,
    ranker: Ranker,
}

impl CompletionMenu {
    /// A menu over `entries` for the word that starts at `anchor`; call
    /// [`filter`](Self::filter) before showing it.
    #[must_use]
    pub fn new(
        entries: Vec<CompletionEntry>,
        encoding: PositionEncoding,
        incomplete: bool,
        anchor: CharIdx,
        buffer: BufferId,
    ) -> Self {
        Self {
            entries,
            encoding,
            incomplete,
            anchor,
            buffer,
            shown: Vec::new(),
            selected: 0,
            ranker: Ranker::new(),
        }
    }

    /// Keeps the entries that match `typed` (the word so far): fuzzy, best
    /// match first, ties in the server's order. An empty word keeps all.
    /// The selection goes back to the first entry.
    pub fn filter(&mut self, typed: &str) {
        let mut scored: Vec<(i32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                self.ranker
                    .score(&e.filter_text, typed)
                    .map(|score| (score, i))
            })
            .collect();
        // Stable: equal scores keep the server's order.
        scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
        self.shown = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
    }

    /// Whether no entry matches.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// Number of entries that match.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    /// The selected entry.
    #[must_use]
    pub fn selected(&self) -> Option<&CompletionEntry> {
        self.shown
            .get(self.selected)
            .and_then(|&i| self.entries.get(i))
    }

    /// Moves the selection by `by`, wrapping around the ends.
    pub fn step(&mut self, by: isize) {
        let len = self.shown.len();
        if len == 0 {
            return;
        }
        let len = isize::try_from(len).unwrap_or(isize::MAX);
        let at = isize::try_from(self.selected).unwrap_or(0);
        self.selected = usize::try_from((at + by).rem_euclid(len)).unwrap_or(0);
    }

    /// The float to draw: at most `rows` entries, scrolled to keep the
    /// selected one in view.
    #[must_use]
    pub fn snapshot(&self, rows: usize) -> CursorFloatSnapshot {
        let rows = rows.max(1);
        let top = (self.selected + 1).saturating_sub(rows);
        let lines = self
            .shown
            .iter()
            .skip(top)
            .take(rows)
            .filter_map(|&i| self.entries.get(i))
            .map(|e| (DiagnosticSeverity::Info, line(e)))
            .collect();
        CursorFloatSnapshot {
            title: TITLE.to_owned(),
            lines,
            plain: true,
            selected: Some(self.selected - top),
        }
    }
}

fn line(entry: &CompletionEntry) -> String {
    let mut text = format!("{} {}", kind_tag(entry.kind), entry.label);
    if let Some(detail) = entry.detail.as_deref().filter(|d| !d.is_empty()) {
        text.push(' ');
        text.push_str(detail);
    }
    // One line only: servers sometimes put a signature over several.
    let one_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if one_line.chars().count() > LINE_CHARS {
        let mut cut: String = one_line.chars().take(LINE_CHARS - 1).collect();
        cut.push('…');
        cut
    } else {
        one_line
    }
}

/// The word before char index `cursor` of `buffer`: where it starts and its text.
#[must_use]
pub fn word_before(buffer: &Buffer, cursor: CharIdx) -> (CharIdx, String) {
    let rope = buffer.rope();
    let end = cursor.0.min(rope.len_chars());
    let mut start = end;
    while start > 0 {
        let c = rope.char(start - 1);
        if !(c.is_alphanumeric() || c == '_') {
            break;
        }
        start -= 1;
    }
    (CharIdx(start), rope.slice(start..end).to_string())
}

#[cfg(test)]
mod tests {
    use ruvi_protocols::lsp::completion::entries;
    use ruvi_protocols::lsp::lsp_types::{CompletionItem, CompletionResponse};

    use super::*;

    fn menu(labels: &[&str]) -> CompletionMenu {
        let items = labels
            .iter()
            .enumerate()
            .map(|(i, l)| CompletionItem {
                label: (*l).to_owned(),
                sort_text: Some(format!("{i:03}")),
                ..CompletionItem::default()
            })
            .collect();
        let (found, incomplete) = entries(CompletionResponse::Array(items));
        CompletionMenu::new(
            found,
            PositionEncoding::Utf8,
            incomplete,
            CharIdx(0),
            BufferId::default(),
        )
    }

    fn shown(menu: &CompletionMenu) -> Vec<&str> {
        menu.shown
            .iter()
            .map(|&i| menu.entries[i].label.as_str())
            .collect()
    }

    #[test]
    fn an_empty_word_keeps_the_servers_order() {
        // Why: right after `.` there is nothing to filter by, and the
        // server's sortText is the best ranking we have.
        let mut m = menu(&["zeta", "alpha", "mid"]);
        m.filter("");
        assert_eq!(shown(&m), ["zeta", "alpha", "mid"]);
    }

    #[test]
    fn typing_narrows_the_list_fuzzily_and_drops_non_matches() {
        let mut m = menu(&["print_all", "println", "format", "pop_front"]);
        m.filter("pl");
        // Fuzzy: `p` then `l` is also in `print_all`; the others have no `l`.
        assert_eq!(shown(&m).len(), 2);
        assert!(shown(&m).contains(&"println"));
        m.filter("pri");
        assert_eq!(shown(&m).len(), 2);
        assert!(!shown(&m).contains(&"format"));
        m.filter("zzz");
        assert!(m.is_empty());
        assert!(m.selected().is_none());
    }

    #[test]
    fn the_selection_wraps_and_resets_when_the_word_changes() {
        let mut m = menu(&["a1", "a2", "a3"]);
        m.filter("a");
        m.step(-1);
        assert_eq!(m.selected().unwrap().label, "a3");
        m.step(1);
        assert_eq!(m.selected().unwrap().label, "a1");
        m.step(1);
        m.filter("a");
        assert_eq!(m.selected().unwrap().label, "a1");
    }

    #[test]
    fn the_float_scrolls_to_keep_the_selection_in_view() {
        let labels: Vec<String> = (0..20).map(|i| format!("item{i:02}")).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut m = menu(&refs);
        m.filter("");
        let first = m.snapshot(5);
        assert_eq!((first.lines.len(), first.selected), (5, Some(0)));
        m.step(7);
        let moved = m.snapshot(5);
        assert_eq!(moved.selected, Some(4), "selection sits on the last row");
        assert!(moved.lines[4].1.contains("item07"));
        assert!(moved.lines[0].1.contains("item03"));
    }

    #[test]
    fn long_and_multiline_entries_fit_one_line() {
        let item = CompletionItem {
            label: "name".into(),
            detail: Some(format!("fn(\n{})", "x".repeat(200))),
            ..CompletionItem::default()
        };
        let (found, _) = entries(CompletionResponse::Array(vec![item]));
        let text = line(&found[0]);
        assert_eq!(text.chars().count(), LINE_CHARS);
        assert!(text.ends_with('…') && !text.contains('\n'));
    }

    #[test]
    fn the_word_before_the_cursor_stops_at_punctuation() {
        let buf = Buffer::from_text("let foo_1 = bar.ba");
        assert_eq!(
            word_before(&buf, CharIdx(18)),
            (CharIdx(16), "ba".to_owned())
        );
        assert_eq!(word_before(&buf, CharIdx(16)), (CharIdx(16), String::new()));
        assert_eq!(
            word_before(&buf, CharIdx(9)),
            (CharIdx(4), "foo_1".to_owned())
        );
    }
}
