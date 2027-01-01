//! What a use of the picker supplies: its items and what a key does with one.
//!
//! Rows are data with theme roles, not colors, so this stays independent of the
//! frontend; [`super::draw`] turns them into terminal cells.

use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::editor::TabId;
use ruvi_tui::ui::{FileIconKind, KeyHint, file_icon};

use crate::features::file_preview::Subject;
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

    /// What highlighting the match at `index` asks the host to do (live preview).
    fn on_select(&self, _index: usize) -> Option<HostRequest> {
        None
    }

    /// What cancelling the picker (`<Esc>` / `<C-c>`) asks the host to do.
    fn on_cancel(&self) -> Option<HostRequest> {
        None
    }

    /// What `<C-s>` on the match at `index` asks the host to do (e.g. save).
    fn save(&self, _index: usize) -> Option<HostRequest> {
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
