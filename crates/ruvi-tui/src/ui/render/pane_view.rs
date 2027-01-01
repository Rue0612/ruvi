//! The window being drawn, as the pane renderers see it.

use std::collections::BTreeMap;

use ruvi_core::breakpoints::BreakpointKind;
use ruvi_core::buffer::LineEnding;
use ruvi_core::coords::{BufferRow, CharIdx, DisplayCol, VisualPoint, VisualRow};
use ruvi_core::diagnostics::DiagnosticRow;
use ruvi_core::diff::DiffRowKind;
use ruvi_core::display_map::DisplayMap;
use ruvi_core::editor::{RenderSnapshot, WindowOptions, WindowRenderSnapshot, WindowStop};
use ruvi_core::git_signs::GitCell;
use ruvi_core::git_signs::GitCounts;
use ruvi_core::highlight::RowHighlights;
use ruvi_core::indent_guides::GuideRow;
use ruvi_core::layout::Rect;
use ruvi_core::todo_comments::TodoRow;

use super::virtual_rows::Between;

/// What the drawing of one window reads.
pub(super) struct PaneView<'a> {
    pub(super) list: Option<&'a ruvi_core::list_panel::ListPanel>,
    /// Where its statusline is when that is not the pane's last row.
    pub(super) statusline_below: Option<u16>,
    pub(super) rect: Rect,
    pub(super) rope: &'a ropey::Rope,
    pub(super) display_map: &'a DisplayMap,
    pub(super) top_visual_row: VisualRow,
    pub(super) left_col: DisplayCol,
    pub(super) cursor: (BufferRow, CharIdx, VisualPoint),
    pub(super) options: &'a WindowOptions,
    pub(super) dirty: bool,
    pub(super) readonly: bool,
    pub(super) truncated: bool,
    pub(super) large_file_guard: bool,
    pub(super) binary_guard: bool,
    pub(super) encoding_lossy: bool,
    pub(super) file_name: Option<&'a str>,
    /// What its statusline shows in place of the file's name.
    pub(super) instead_of_name: Option<&'a str>,
    pub(super) view: bool,
    pub(super) active: bool,
    pub(super) diff_highlights: Option<&'a BTreeMap<BufferRow, DiffRowKind>>,
    pub(super) diff_inline: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    pub(super) between: Between<'a>,
    pub(super) search_highlights: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    pub(super) search_match_count: Option<(usize, usize)>,
    pub(super) yank_highlights: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    pub(super) word_uses: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    pub(super) current_search_match: Option<(BufferRow, usize, usize)>,
    pub(super) syntax_highlights: Option<&'a BTreeMap<BufferRow, RowHighlights>>,
    pub(super) fold_markers: Option<&'a BTreeMap<BufferRow, bool>>,
    pub(super) mark_signs: Option<&'a BTreeMap<BufferRow, char>>,
    pub(super) breakpoints: Option<&'a BTreeMap<BufferRow, BreakpointKind>>,
    pub(super) stop: Option<&'a WindowStop>,
    pub(super) git_signs: Option<&'a BTreeMap<BufferRow, GitCell>>,
    pub(super) indent_guides: Option<&'a BTreeMap<BufferRow, GuideRow>>,
    pub(super) todo_comments: Option<&'a BTreeMap<BufferRow, TodoRow>>,
    pub(super) diagnostics: Option<&'a BTreeMap<BufferRow, DiagnosticRow>>,
    pub(super) diagnostic_counts: [usize; 4],
    pub(super) git_counts: GitCounts,
    /// Who last changed the cursor's row, shown after its text.
    pub(super) line_blame: Option<&'a (BufferRow, String)>,
    pub(super) filetype: Option<&'a str>,
    pub(super) line_ending: LineEnding,
}

impl<'a> PaneView<'a> {
    /// Builds a single-pane view from `snapshot`, taking per-window overlays
    /// from `window` when present and falling back to empty defaults otherwise.
    pub(super) fn from_snapshot(
        snapshot: &'a RenderSnapshot,
        rect: Rect,
        window: Option<&'a WindowRenderSnapshot>,
    ) -> Self {
        Self {
            rect,
            rope: &snapshot.rope,
            display_map: &snapshot.display_map,
            top_visual_row: snapshot.top_visual_row,
            left_col: snapshot.left_col,
            cursor: snapshot.cursor,
            options: &snapshot.options,
            dirty: snapshot.dirty,
            readonly: snapshot.readonly,
            truncated: snapshot.truncated,
            large_file_guard: snapshot.large_file_guard,
            binary_guard: snapshot.binary_guard,
            encoding_lossy: snapshot.encoding_lossy,
            file_name: snapshot.file_name.as_deref(),
            instead_of_name: None,
            view: snapshot.view,
            list: window.and_then(|w| w.list.as_deref()),
            active: true,
            diff_highlights: window.map(|w| w.diff_highlights.as_ref()),
            diff_inline: window.map(|w| &w.diff_inline),
            between: window.map_or(Between::NONE, Between::of),
            statusline_below: None,
            search_highlights: window.map(|w| &w.search_highlights),
            search_match_count: window.and_then(|w| w.search_match_count),
            yank_highlights: window.map(|w| &w.yank_highlights),
            word_uses: window.map(|w| &w.word_uses),
            current_search_match: window.and_then(|w| w.current_search_match),
            syntax_highlights: window.map(|w| &w.syntax_highlights),
            fold_markers: window.map(|w| &w.fold_markers),
            mark_signs: window.map(|w| &w.mark_signs),
            breakpoints: window.map(|w| &w.breakpoints),
            stop: window.map(|w| &w.stop),
            git_signs: window.map(|w| &w.git_signs),
            indent_guides: window.map(|w| &w.indent_guides),
            todo_comments: window.map(|w| &w.todo_comments),
            diagnostics: window.map(|w| &w.diagnostics),
            diagnostic_counts: window.map_or([0; 4], |w| w.diagnostic_counts),
            git_counts: window.map_or_else(GitCounts::default, |w| w.git_counts),
            line_blame: window.and_then(|w| w.line_blame.as_ref()),
            filetype: window.and_then(|w| w.filetype.as_deref()),
            line_ending: window.map_or(LineEnding::Lf, |w| w.line_ending),
        }
    }

    /// Builds a pane view from a per-window snapshot.
    pub(super) fn from_window(win: &'a WindowRenderSnapshot) -> Self {
        Self {
            rect: win.rect,
            rope: &win.rope,
            display_map: &win.display_map,
            top_visual_row: win.top_visual_row,
            left_col: win.left_col,
            cursor: win.cursor,
            options: &win.options,
            dirty: win.dirty,
            readonly: win.readonly,
            truncated: win.truncated,
            large_file_guard: win.large_file_guard,
            binary_guard: win.binary_guard,
            encoding_lossy: win.encoding_lossy,
            file_name: win.file_name.as_deref(),
            instead_of_name: None,
            view: win.view,
            list: win.list.as_deref(),
            active: win.active,
            diff_highlights: Some(&win.diff_highlights),
            diff_inline: Some(&win.diff_inline),
            between: Between::of(win),
            statusline_below: win.statusline_below,
            search_highlights: Some(&win.search_highlights),
            search_match_count: win.search_match_count,
            yank_highlights: Some(&win.yank_highlights),
            word_uses: Some(&win.word_uses),
            current_search_match: win.current_search_match,
            syntax_highlights: Some(&win.syntax_highlights),
            fold_markers: Some(&win.fold_markers),
            mark_signs: Some(&win.mark_signs),
            breakpoints: Some(&win.breakpoints),
            stop: Some(&win.stop),
            git_signs: Some(&win.git_signs),
            indent_guides: Some(&win.indent_guides),
            todo_comments: Some(&win.todo_comments),
            diagnostics: Some(&win.diagnostics),
            diagnostic_counts: win.diagnostic_counts,
            git_counts: win.git_counts,
            line_blame: win.line_blame.as_ref(),
            filetype: win.filetype.as_deref(),
            line_ending: win.line_ending,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use ruvi_core::editor::EditorState;

    use super::*;

    fn sample_snapshot_and_window() -> (RenderSnapshot, WindowRenderSnapshot) {
        let mut editor = EditorState::new();
        editor.open_text("alpha\nbeta\n", None);
        editor.set_viewport(80, 24);
        let mut snapshot = editor.render_snapshot("NORMAL", None, None);
        let mut win = snapshot.windows.pop().expect("active window snapshot");

        snapshot.top_visual_row = VisualRow(2);
        snapshot.left_col = DisplayCol(3);
        snapshot.cursor = (
            BufferRow(1),
            CharIdx(6),
            VisualPoint::new(VisualRow(1), DisplayCol(0)),
        );
        snapshot.dirty = true;
        snapshot.readonly = true;
        snapshot.truncated = true;
        snapshot.large_file_guard = true;
        snapshot.binary_guard = true;
        snapshot.encoding_lossy = true;
        snapshot.file_name = Some("snap.rs".to_owned());
        snapshot.view = true;

        win.rect = Rect {
            row: 1,
            col: 2,
            width: 40,
            height: 12,
        };
        win.statusline_below = Some(15);
        win.top_visual_row = VisualRow(4);
        win.left_col = DisplayCol(5);
        win.cursor = (
            BufferRow(0),
            CharIdx(1),
            VisualPoint::new(VisualRow(0), DisplayCol(1)),
        );
        win.dirty = false;
        win.readonly = false;
        win.truncated = false;
        win.large_file_guard = false;
        win.binary_guard = false;
        win.encoding_lossy = false;
        win.file_name = Some("win.rs".to_owned());
        win.view = false;
        win.active = false;
        win.diff_filler_eof = 2;
        win.search_match_count = Some((2, 7));
        win.current_search_match = Some((BufferRow(1), 0, 4));
        win.diagnostic_counts = [1, 2, 3, 4];
        win.git_counts = GitCounts {
            added: 3,
            changed: 2,
            removed: 1,
        };
        win.line_blame = Some((BufferRow(1), "alice".to_owned()));
        win.filetype = Some("rust".to_owned());
        win.line_ending = LineEnding::CrLf;

        (snapshot, win)
    }

    fn same_ref<T>(a: &T, b: &T) -> bool {
        ptr::eq(a, b)
    }

    fn assert_window_overlays(pane: &PaneView<'_>, win: &WindowRenderSnapshot) {
        assert_eq!(pane.list.is_some(), win.list.is_some());
        assert!(same_ref(
            pane.diff_highlights.unwrap(),
            win.diff_highlights.as_ref()
        ));
        assert!(same_ref(pane.diff_inline.unwrap(), &win.diff_inline));
        assert!(same_ref(
            pane.between.filler_before.unwrap(),
            win.diff_filler_before.as_ref()
        ));
        assert_eq!(pane.between.filler_eof, win.diff_filler_eof);
        assert!(same_ref(
            pane.between.virtual_lines.unwrap(),
            &win.virtual_lines
        ));
        assert!(same_ref(pane.between.list_rows.unwrap(), &win.list_rows));
        assert!(same_ref(
            pane.search_highlights.unwrap(),
            &win.search_highlights
        ));
        assert_eq!(pane.search_match_count, win.search_match_count);
        assert!(same_ref(
            pane.yank_highlights.unwrap(),
            &win.yank_highlights
        ));
        assert!(same_ref(pane.word_uses.unwrap(), &win.word_uses));
        assert_eq!(pane.current_search_match, win.current_search_match);
        assert!(same_ref(
            pane.syntax_highlights.unwrap(),
            &win.syntax_highlights
        ));
        assert!(same_ref(pane.fold_markers.unwrap(), &win.fold_markers));
        assert!(same_ref(pane.mark_signs.unwrap(), &win.mark_signs));
        assert!(same_ref(pane.breakpoints.unwrap(), &win.breakpoints));
        assert!(same_ref(pane.stop.unwrap(), &win.stop));
        assert!(same_ref(pane.git_signs.unwrap(), &win.git_signs));
        assert!(same_ref(pane.indent_guides.unwrap(), &win.indent_guides));
        assert!(same_ref(pane.todo_comments.unwrap(), &win.todo_comments));
        assert!(same_ref(pane.diagnostics.unwrap(), &win.diagnostics));
        assert_eq!(pane.diagnostic_counts, win.diagnostic_counts);
        assert_eq!(pane.git_counts, win.git_counts);
        assert_eq!(pane.line_blame, win.line_blame.as_ref());
        assert_eq!(pane.filetype, win.filetype.as_deref());
        assert_eq!(pane.line_ending, win.line_ending);
    }

    #[test]
    fn from_snapshot_without_window_uses_snapshot_fields_and_overlay_defaults() {
        let (snapshot, _) = sample_snapshot_and_window();
        let rect = Rect {
            row: 1,
            col: 0,
            width: 80,
            height: 22,
        };

        let pane = PaneView::from_snapshot(&snapshot, rect, None);

        assert_eq!(pane.rect, rect);
        assert!(same_ref(pane.rope, &snapshot.rope));
        assert!(same_ref(pane.display_map, snapshot.display_map.as_ref()));
        assert_eq!(pane.top_visual_row, snapshot.top_visual_row);
        assert_eq!(pane.left_col, snapshot.left_col);
        assert_eq!(pane.cursor, snapshot.cursor);
        assert!(same_ref(pane.options, &snapshot.options));
        assert_eq!(pane.dirty, snapshot.dirty);
        assert_eq!(pane.readonly, snapshot.readonly);
        assert_eq!(pane.truncated, snapshot.truncated);
        assert_eq!(pane.large_file_guard, snapshot.large_file_guard);
        assert_eq!(pane.binary_guard, snapshot.binary_guard);
        assert_eq!(pane.encoding_lossy, snapshot.encoding_lossy);
        assert_eq!(pane.file_name, snapshot.file_name.as_deref());
        assert_eq!(pane.instead_of_name, None);
        assert_eq!(pane.view, snapshot.view);
        assert!(pane.active);
        assert_eq!(pane.statusline_below, None);

        assert!(pane.list.is_none());
        assert!(pane.diff_highlights.is_none());
        assert!(pane.diff_inline.is_none());
        assert!(pane.between.filler_before.is_none());
        assert_eq!(pane.between.filler_eof, 0);
        assert!(pane.between.virtual_lines.is_none());
        assert!(pane.between.list_rows.is_none());
        assert!(pane.search_highlights.is_none());
        assert_eq!(pane.search_match_count, None);
        assert!(pane.yank_highlights.is_none());
        assert!(pane.word_uses.is_none());
        assert_eq!(pane.current_search_match, None);
        assert!(pane.syntax_highlights.is_none());
        assert!(pane.fold_markers.is_none());
        assert!(pane.mark_signs.is_none());
        assert!(pane.breakpoints.is_none());
        assert!(pane.stop.is_none());
        assert!(pane.git_signs.is_none());
        assert!(pane.indent_guides.is_none());
        assert!(pane.todo_comments.is_none());
        assert!(pane.diagnostics.is_none());
        assert_eq!(pane.diagnostic_counts, [0; 4]);
        assert_eq!(pane.git_counts, GitCounts::default());
        assert_eq!(pane.line_blame, None);
        assert_eq!(pane.filetype, None);
        assert_eq!(pane.line_ending, LineEnding::Lf);
    }

    #[test]
    fn from_snapshot_with_window_uses_snapshot_core_and_window_overlays() {
        let (snapshot, win) = sample_snapshot_and_window();
        let rect = Rect {
            row: 0,
            col: 0,
            width: 80,
            height: 23,
        };

        let pane = PaneView::from_snapshot(&snapshot, rect, Some(&win));

        assert_eq!(pane.rect, rect);
        assert!(same_ref(pane.rope, &snapshot.rope));
        assert!(same_ref(pane.display_map, snapshot.display_map.as_ref()));
        assert_eq!(pane.top_visual_row, snapshot.top_visual_row);
        assert_eq!(pane.left_col, snapshot.left_col);
        assert_eq!(pane.cursor, snapshot.cursor);
        assert!(same_ref(pane.options, &snapshot.options));
        assert_eq!(pane.dirty, snapshot.dirty);
        assert_eq!(pane.readonly, snapshot.readonly);
        assert_eq!(pane.truncated, snapshot.truncated);
        assert_eq!(pane.large_file_guard, snapshot.large_file_guard);
        assert_eq!(pane.binary_guard, snapshot.binary_guard);
        assert_eq!(pane.encoding_lossy, snapshot.encoding_lossy);
        assert_eq!(pane.file_name, snapshot.file_name.as_deref());
        assert_eq!(pane.instead_of_name, None);
        assert_eq!(pane.view, snapshot.view);
        assert!(pane.active);
        assert_eq!(pane.statusline_below, None);

        assert_window_overlays(&pane, &win);
    }

    #[test]
    fn from_window_maps_window_core_and_overlays() {
        let (_, win) = sample_snapshot_and_window();

        let pane = PaneView::from_window(&win);

        assert_eq!(pane.rect, win.rect);
        assert_eq!(pane.statusline_below, win.statusline_below);
        assert_eq!(pane.active, win.active);
        assert!(same_ref(pane.rope, &win.rope));
        assert!(same_ref(pane.display_map, win.display_map.as_ref()));
        assert_eq!(pane.top_visual_row, win.top_visual_row);
        assert_eq!(pane.left_col, win.left_col);
        assert_eq!(pane.cursor, win.cursor);
        assert!(same_ref(pane.options, &win.options));
        assert_eq!(pane.dirty, win.dirty);
        assert_eq!(pane.readonly, win.readonly);
        assert_eq!(pane.truncated, win.truncated);
        assert_eq!(pane.large_file_guard, win.large_file_guard);
        assert_eq!(pane.binary_guard, win.binary_guard);
        assert_eq!(pane.encoding_lossy, win.encoding_lossy);
        assert_eq!(pane.file_name, win.file_name.as_deref());
        assert_eq!(pane.instead_of_name, None);
        assert_eq!(pane.view, win.view);

        assert_window_overlays(&pane, &win);
    }
}
