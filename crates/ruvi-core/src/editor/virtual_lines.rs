//! Virtual lines: rows a window draws between its buffer's lines that are
//! not text of the buffer, such as the deleted lines of a review's inline
//! view and the explanation of a map node over its code (decision 0031).
//! They take no part in editing or motions.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{BufferId, BufferRow, EditorState, WindowId, WindowState};
use crate::diagnostics::DiagnosticSeverity;
use crate::diff::DiffRowKind;
use crate::review::HunkDecision;

/// What a virtual line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VirtualLineKind {
    /// A line the change deletes.
    Deleted,
    /// A line of a plugin diagnostic's message, under the line it is about.
    Diagnostic {
        /// Display columns from the start of the text.
        indent: u16,
        /// Columns from there to the message, after the line that leads to it.
        lead: u16,
        /// Width of the message: its longest line.
        width: u16,
        /// Whose color it has.
        severity: DiagnosticSeverity,
    },
    /// A line of a note drawn like a box of the map: the explanation of a
    /// map node above its code.
    Note {
        /// Display columns from the start of the text to the note's left
        /// line: the first column of the code it explains.
        indent: u16,
        /// Width of the note in cells, its left line included. 0 is an
        /// empty row that keeps the note apart from the code.
        width: u16,
        /// Whether this is the note's first line, its title.
        title: bool,
        /// The node's kind, whose color the note's left line has.
        kind: crate::flow::FlowNodeKind,
    },
}

/// What a row of a list of texts is, in a review that shows one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListRow {
    /// The heading of a text, with the user's answer to it; `None` when
    /// nothing is left of the text.
    Heading(Option<HunkDecision>),
    /// The first line of a text.
    Title,
}

/// One virtual line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualLine {
    /// Its text, one line with no line break.
    pub text: String,
    /// What it shows.
    pub kind: VirtualLineKind,
}

/// The virtual lines of one window, for one buffer: they show only while
/// the window shows that buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowVirtualLines {
    /// The buffer they belong to.
    pub buffer: BufferId,
    /// Lines drawn above each buffer row; a row past the last line holds
    /// those drawn after the end of the buffer.
    pub before: BTreeMap<BufferRow, Vec<VirtualLine>>,
    /// How each buffer row is highlighted, as in diff mode.
    pub row_kinds: BTreeMap<BufferRow, DiffRowKind>,
    /// The headings and titles of a list of texts.
    pub list_rows: BTreeMap<BufferRow, ListRow>,
}

impl EditorState {
    /// Sets (or, with `None`, removes) the virtual lines of window `win`.
    /// Returns `false` when there is no such window.
    pub fn set_window_virtual_lines(
        &mut self,
        win: WindowId,
        lines: Option<WindowVirtualLines>,
    ) -> bool {
        let Some(window) = self.windows.get_mut(&win) else {
            return false;
        };
        window.virtual_lines = lines.map(Arc::new);
        true
    }

    /// The virtual lines set on window `win`, whichever buffer it shows.
    #[must_use]
    pub fn window_virtual_lines(&self, win: WindowId) -> Option<&WindowVirtualLines> {
        self.windows.get(&win)?.virtual_lines.as_deref()
    }
}

/// The virtual lines `win` draws now: none when it shows another buffer
/// than the one they belong to.
pub(super) fn shown_virtual_lines(win: &WindowState) -> Option<&WindowVirtualLines> {
    win.virtual_lines
        .as_deref()
        .filter(|lines| lines.buffer == win.buffer_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::CharIdx;

    const VIEW_COLS: u16 = 40;
    const VIEW_ROWS: u16 = 10;

    fn deleted(count: usize) -> Vec<VirtualLine> {
        (0..count)
            .map(|i| VirtualLine {
                text: format!("old {i}"),
                kind: VirtualLineKind::Deleted,
            })
            .collect()
    }

    /// Virtual lines take screen rows, so moving the cursor down scrolls
    /// earlier than it would without them; they show only with the buffer
    /// they belong to.
    #[test]
    fn virtual_lines_count_when_the_cursor_nears_the_bottom() {
        let mut editor = EditorState::new();
        let text: String = (0..30).map(|i| format!("line {i}\n")).collect();
        let buffer = editor.open_text(&text, None);
        editor.window_options_mut().scrolloff = 0;
        editor.set_viewport(VIEW_COLS, VIEW_ROWS);
        let win = editor.active_window().id;
        let before = BTreeMap::from([(BufferRow(3), deleted(5))]);
        let lines = WindowVirtualLines {
            buffer,
            before,
            ..WindowVirtualLines::default()
        };
        assert!(editor.set_window_virtual_lines(win, Some(lines)));

        let rope = editor.active_buffer().rope();
        editor.set_cursor(CharIdx(rope.line_to_char(9)));
        // From row 3 down, rows 3..=9 and the 5 virtual lines above row 3
        // need 12 rows; from row 4 down they need 6: the top moves to 4.
        assert_eq!(editor.active_window().top_visual_row.0, 4);
        let snapshot = editor.render_snapshot("NORMAL", None, None);
        assert_eq!(snapshot.windows[0].virtual_lines[&BufferRow(3)].len(), 5);

        let other = editor.open_text("other\n", None);
        assert_eq!(editor.active_buffer_id(), other);
        let snapshot = editor.render_snapshot("NORMAL", None, None);
        assert!(snapshot.windows[0].virtual_lines.is_empty());
        assert!(editor.set_window_virtual_lines(win, None));
    }
}
