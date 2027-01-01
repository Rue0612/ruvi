//! What a use of the picker supplies: its items and what a key does with one.
//!
//! Rows are data with theme roles, not colors, so this stays independent of the
//! frontend; [`super::draw`] turns them into terminal cells.

use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::editor::TabId;
use ruvi_core::git_signs::FileState;
use ruvi_tui::ui::{FileIconKind, KeyHint, file_icon};

use crate::features::file_preview::Subject;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;

/// What the list area shows when there are no rows to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisplayState {
    /// Background `FileIndex::scan` is still running.
    Indexing,
    /// Background `grep::search` (or its debounce) is in flight.
    Searching,
    /// Source is ready and waiting for the user to type a query.
    IdlePrompt,
    /// Source has no items at all (e.g. empty project or no pending items).
    Empty(&'static str),
    /// Source is ready to show matches (or a zero-matches message for a query).
    Ready,
}

/// One use of the picker. The picker owns the query, the selection, the scroll
/// and the keys; the source owns the items.
pub(crate) trait PickerSource: Any {
    /// Name of the list, shown in the search field.
    fn title(&self) -> &'static str;

    /// Matches and items, as shown after the name.
    fn count(&self) -> String;

    /// Number of matches.
    fn len(&self) -> usize;

    /// Current display state for rendering empty/loading messages.
    fn display_state(&self, query: &str) -> DisplayState;

    /// What the keys do, shown at the bottom of the box.
    fn keys(&self) -> &'static [KeyHint<'static>];

    /// Matches the items against `query` again.
    fn filter(&mut self, query: &str);

    /// The matches in `range`, ready to draw.
    fn rows(&self, range: Range<usize>, query: &str) -> Vec<Row<'_>>;

    /// What `<CR>` on the match at `index` asks the host to do.
    fn accept(&self, index: usize) -> Option<HostRequest>;

    /// Whether the list opens ready to choose, with keys that act on its
    /// rows, and searches only after `/`.
    fn opens_choosing(&self) -> bool {
        false
    }

    /// The tab the match at `index` stands for, which its keys and its menu
    /// act on.
    fn tab(&self, _index: usize) -> Option<TabId> {
        None
    }

    /// Whether the list is of themes: the screen behind it shows the selected
    /// one, in its full colors.
    fn lists_themes(&self) -> bool {
        false
    }

    /// Whether the list is of things with a text to show beside it.
    fn previews(&self) -> bool {
        false
    }

    /// Whose text to show while the match at `index` is selected.
    fn preview(&self, _index: usize) -> Option<Subject> {
        None
    }

    /// What `<C-t>` on the match at `index` asks the host to do: show where
    /// it is, such as in the file tree.
    fn reveal(&self, _index: usize) -> Option<HostRequest> {
        None
    }
}

/// `3 of 12`, or only `12` when nothing is left out.
pub(crate) fn count_of(matches: usize, total: usize) -> String {
    if matches == total {
        total.to_string()
    } else {
        format!("{matches} of {total}")
    }
}

/// The part of the theme a piece of a row is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Text,
    Muted,
    /// What the query matched.
    Match,
    Icon(FileIconKind),
    /// The mark of a file that differs from the last commit.
    Change(FileState),
}

/// Text drawn in one role.
pub(crate) struct Span<'a> {
    pub(crate) text: Cow<'a, str>,
    pub(crate) role: Role,
}

impl<'a> Span<'a> {
    pub(crate) fn new(text: impl Into<Cow<'a, str>>, role: Role) -> Self {
        Self {
            text: text.into(),
            role,
        }
    }

    /// The icon of the file `name` and the blanks after it: two, because many
    /// fonts draw the icon wider than its cell.
    pub(crate) fn file_icon(name: &str) -> Self {
        let (glyph, kind) = file_icon(name);
        Self::new(format!("{glyph}  "), Role::Icon(kind))
    }
}

/// One match in the list.
#[derive(Default)]
pub(crate) struct Row<'a> {
    /// The mark of a problem, before all the rest.
    pub(crate) severity: Option<DiagnosticSeverity>,
    /// A first column of fixed width.
    pub(crate) label: Option<Span<'a>>,
    /// The row itself, after the label.
    pub(crate) spans: Vec<Span<'a>>,
    /// Kept whole at the right edge; `spans` are cut before it.
    pub(crate) right: Option<Span<'a>>,
}

/// Turns `text` into one [`Span`] per character: [`Role::Match`] where
/// `query` matched and `base_role(byte_offset)` everywhere else.
pub(crate) fn highlight_spans_with<'a>(
    text: &'a str,
    query: &str,
    ranker: &mut Ranker,
    mut base_role: impl FnMut(usize) -> Role,
) -> Vec<Span<'a>> {
    let matched = ranker.match_positions(text, query);
    text.char_indices()
        .enumerate()
        .map(|(i, (byte, ch))| {
            let role = if matched.binary_search(&i).is_ok() {
                Role::Match
            } else {
                base_role(byte)
            };
            Span::new(&text[byte..byte + ch.len_utf8()], role)
        })
        .collect()
}

/// Turns `text` into one [`Span`] per character: [`Role::Match`] where
/// `query` matched and [`Role::Text`] everywhere else.
pub(crate) fn highlight_spans<'a>(
    text: &'a str,
    query: &str,
    ranker: &mut Ranker,
) -> Vec<Span<'a>> {
    highlight_spans_with(text, query, ranker, |_| Role::Text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs<'a>(spans: &'a [Span<'a>]) -> Vec<(&'a str, Role)> {
        spans.iter().map(|s| (s.text.as_ref(), s.role)).collect()
    }

    #[test]
    fn empty_query_uses_base_role_for_every_char() {
        let mut ranker = Ranker::new();
        let spans = highlight_spans("abc", "", &mut ranker);
        assert_eq!(
            pairs(&spans),
            vec![("a", Role::Text), ("b", Role::Text), ("c", Role::Text)]
        );
    }

    #[test]
    fn partial_match_highlights_only_matched_chars() {
        let mut ranker = Ranker::new();
        let spans = highlight_spans("main.rs", "mr", &mut ranker);
        assert_eq!(
            pairs(&spans),
            vec![
                ("m", Role::Match),
                ("a", Role::Text),
                ("i", Role::Text),
                ("n", Role::Text),
                (".", Role::Text),
                ("r", Role::Match),
                ("s", Role::Text),
            ]
        );
    }

    #[test]
    fn multibyte_utf8_preserves_char_slices_and_byte_offsets() {
        let mut ranker = Ranker::new();
        let text = "目录/αβ";
        let name_start = text.rfind('/').map_or(0, |i| i + 1);
        let spans = highlight_spans_with(text, "β", &mut ranker, |byte| {
            if byte >= name_start {
                Role::Text
            } else {
                Role::Muted
            }
        });
        assert_eq!(
            pairs(&spans),
            vec![
                ("目", Role::Muted),
                ("录", Role::Muted),
                ("/", Role::Muted),
                ("α", Role::Text),
                ("β", Role::Match),
            ]
        );
    }

    #[test]
    fn dynamic_base_role_overridden_by_match() {
        let mut ranker = Ranker::new();
        let text = "src/lib.rs";
        let name_start = text.rfind('/').map_or(0, |i| i + 1);
        let spans = highlight_spans_with(text, "sl", &mut ranker, |byte| {
            if byte >= name_start {
                Role::Text
            } else {
                Role::Muted
            }
        });
        assert_eq!(
            pairs(&spans),
            vec![
                ("s", Role::Match),
                ("r", Role::Muted),
                ("c", Role::Muted),
                ("/", Role::Muted),
                ("l", Role::Match),
                ("i", Role::Text),
                ("b", Role::Text),
                (".", Role::Text),
                ("r", Role::Text),
                ("s", Role::Text),
            ]
        );
    }
}
