//! The window being drawn, as the pane renderers see it.

use std::collections::BTreeMap;

use ruvi_core::breakpoints::BreakpointKind;
use ruvi_core::buffer::LineEnding;
use ruvi_core::coords::{BufferRow, CharIdx, DisplayCol, VisualPoint, VisualRow};
use ruvi_core::diagnostics::DiagnosticRow;
use ruvi_core::diff::DiffRowKind;
use ruvi_core::display_map::DisplayMap;
use ruvi_core::editor::{WindowOptions, WindowStop};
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
