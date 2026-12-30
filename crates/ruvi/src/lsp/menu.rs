//! The completion menu: which entries match what is typed and which one is
//! selected. Pure data; [`super::sync_completion`] feeds it and applies the
//! chosen entry, and the editor draws [`CompletionMenu::snapshot`].

use std::ops::Range;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, CursorFloatSnapshot, FloatInk, FloatSpan, FloatStyle};
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::PositionEncoding;
use ruvi_protocols::lsp::completion::CompletionEntry;
use ruvi_protocols::lsp::lsp_types::CompletionItemKind;
use ruvi_tui::ui::file_icon;

use crate::file_index::Ranker;

const FOLDER_ICON: &str = "\u{e5ff}";

/// Longest menu line, in characters (the label, then the detail).
const LINE_CHARS: usize = 60;

/// The widest name the details are lined up after, and the space between.
const NAME_CHARS: usize = 32;
const DETAIL_GAP: usize = 2;

/// What the menu shows for an entry of `kind`: three characters.
fn kind_tag(kind: Option<CompletionItemKind>) -> &'static str {
    match kind {
        Some(CompletionItemKind::Method | CompletionItemKind::Function) => "fn ",
        Some(CompletionItemKind::Constructor) => "new",
        Some(CompletionItemKind::Field | CompletionItemKind::Property) => "fld",
        Some(CompletionItemKind::Variable) => "var",
        Some(CompletionItemKind::Class) => "cls",
        Some(CompletionItemKind::Interface) => "ifc",
        Some(CompletionItemKind::Struct) => "str",
        Some(CompletionItemKind::Enum) => "enm",
        Some(CompletionItemKind::EnumMember) => "var",
        Some(CompletionItemKind::Module) => "mod",
        Some(CompletionItemKind::Keyword) => "kw ",
        Some(CompletionItemKind::Snippet) => "snp",
        Some(CompletionItemKind::Constant) => "cst",
        Some(CompletionItemKind::File) => "fil",
        Some(CompletionItemKind::Folder) => "dir",
        Some(CompletionItemKind::TypeParameter) => "typ",
        _ => "   ",
    }
}

/// The icon of a file or folder, as wide as a [`kind_tag`], and its color.
fn file_tag(entry: &CompletionEntry) -> (String, Option<FloatStyle>) {
    let (icon, style) = if entry.kind == Some(CompletionItemKind::Folder) {
        (FOLDER_ICON, FloatStyle::FolderIcon)
    } else {
        let (icon, kind) = file_icon(&entry.label);
        (icon, FloatStyle::FileIcon(kind.name()))
    };
    // Two blanks: many terminals draw the icon wider than its cell.
    (format!("{icon}  "), Some(style))
}

/// The entries a server or a folder offered at one place, and how they are shown.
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
    /// The server that knows the rest of an entry, and the text the list is
    /// for. `None` when the entries are complete.
    pub made_by: Option<(String, BufferVersion)>,
    /// Indices into `entries` that match the typed word, best first.
    shown: Vec<usize>,
    /// Position in `shown` of the selected entry.
    selected: usize,
    /// For each of `shown`, the chars of its label the typed word matched.
    matched: Vec<Vec<usize>>,
    ranker: Ranker,
    /// Set when the entries are of a folder: whether they have icons.
    icons: Option<bool>,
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
            made_by: None,
            shown: Vec::new(),
            selected: 0,
            matched: Vec::new(),
            ranker: Ranker::new(),
            icons: None,
        }
    }

    /// The same menu for the entries of a folder, with file `icons` or not.
    #[must_use]
    pub const fn of_folder(mut self, icons: bool) -> Self {
        self.icons = Some(icons);
        self
    }

    /// Whether the entries are of a folder.
    #[must_use]
    pub const fn is_of_folder(&self) -> bool {
        self.icons.is_some()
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
        self.matched = self
            .shown
            .iter()
            .map(|&i| {
                let label = &self.entries[i].label;
                self.ranker.match_positions(label, typed)
            })
            .collect();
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
        let visible: Vec<(&CompletionEntry, &[usize])> = self
            .shown
            .iter()
            .zip(&self.matched)
            .skip(top)
            .take(rows)
            .filter_map(|(&i, matched)| Some((self.entries.get(i)?, matched.as_slice())))
            .collect();
        // The types start in one column, after the longest of the names.
        let names = visible.iter().map(|(e, _)| e.label.chars().count()).max();
        let names = names.unwrap_or(0).min(NAME_CHARS);
        let mut lines = Vec::new();
        let mut spans = Vec::new();
        for (row, (entry, matched)) in visible.into_iter().enumerate() {
            let (text, marks) = line(entry, matched, names, self.icons == Some(true));
            spans.extend(marks.into_iter().map(|(bytes, style)| FloatSpan {
                line: row,
                bytes,
                style,
            }));
            lines.push((FloatInk::Plain, text));
        }
        CursorFloatSnapshot {
            title: String::new(),
            lines,
            selected: Some(self.selected - top),
            scroll_offset: 0,
            spans,
        }
    }
}

/// The line of `entry`, its name padded to `names` chars, and what marks it:
/// the chars `matched` of the name and the detail, which is muted.
fn line(
    entry: &CompletionEntry,
    matched: &[usize],
    names: usize,
    icons: bool,
) -> (String, Vec<(Range<usize>, FloatStyle)>) {
    let (tag, icon) = if icons {
        file_tag(entry)
    } else {
        (kind_tag(entry.kind).to_owned(), None)
    };
    // One line only: servers sometimes put a signature over several.
    let plain = |text: &str| -> String {
        text.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };
    let name = plain(&entry.label);
    let mut text = format!("{tag} {name}");
    let start = tag.len() + 1;
    let icon = icon.map(|style| (0..tag.len(), style));
    let letters = name
        .char_indices()
        .enumerate()
        .filter(|(n, _)| matched.binary_search(n).is_ok())
        .map(|(_, (at, ch))| (start + at..start + at + ch.len_utf8(), FloatStyle::Match));
    let mut marks: Vec<(Range<usize>, FloatStyle)> = icon.into_iter().chain(letters).collect();
    if let Some(detail) = entry.detail.as_deref().filter(|d| !d.is_empty()) {
        let pad = names.saturating_sub(name.chars().count()) + DETAIL_GAP;
        text.push_str(&" ".repeat(pad));
        let from = text.len();
        text.push_str(&plain(detail));
        marks.push((from..text.len(), FloatStyle::Muted));
    }
    if let Some((cut, _)) = text.char_indices().nth(LINE_CHARS)
        && cut < text.len()
    {
        let end = text.char_indices().nth(LINE_CHARS - 1).map_or(cut, |c| c.0);
        text.truncate(end);
        text.push('…');
        for (bytes, _) in &mut marks {
            bytes.start = bytes.start.min(end);
            bytes.end = bytes.end.min(end);
        }
        marks.retain(|(bytes, _)| !bytes.is_empty());
    }
    (text, marks)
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
        let (found, incomplete) = entries(CompletionResponse::CompletionItemList(items));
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
        let (found, _) = entries(CompletionResponse::CompletionItemList(vec![item]));
        let (text, _) = line(&found[0], &[], 0, false);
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

    #[test]
    fn typed_letters_are_marked_and_types_are_muted_in_one_column() {
        let items = [("count_lines", "fn()"), ("count", "usize")]
            .map(|(label, detail)| CompletionItem {
                label: label.to_owned(),
                detail: Some(detail.to_owned()),
                ..CompletionItem::default()
            })
            .to_vec();
        let (found, incomplete) = entries(CompletionResponse::CompletionItemList(items));
        let mut menu = CompletionMenu::new(
            found,
            PositionEncoding::Utf8,
            incomplete,
            CharIdx(0),
            BufferId::default(),
        );
        menu.filter("co");
        let shown = menu.snapshot(10);
        let column = |row: usize, detail: &str| shown.lines[row].1.find(detail);
        let other = |row: usize| shown.lines[row].1.contains("usize");
        let (short, long) = if other(0) { (0, 1) } else { (1, 0) };
        assert_eq!(column(short, "usize"), column(long, "fn()"));
        let marked = |style| {
            let span = shown
                .spans
                .iter()
                .find(|s| s.line == short && s.style == style);
            span.map(|s| &shown.lines[short].1[s.bytes.clone()])
        };
        assert_eq!(marked(FloatStyle::Match), Some("c"));
        assert_eq!(marked(FloatStyle::Muted), Some("usize"));
    }
}
