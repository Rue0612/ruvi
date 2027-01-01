//! Viewport renderer and theme palette.

mod bars;
mod cmdline;
pub(crate) mod contrast;
mod cursor_color;
mod cursor_float;
mod debug_draw;
mod diagnostic_draw;
mod gutter;
mod inlay_draw;
mod line_blame;
mod list_draw;
pub(crate) mod match_colors;
pub(crate) mod message;
mod numbers;
mod oklab;
mod pane;
mod pane_ranges;
mod pane_view;
mod substitute_preview;
mod tab_draw;
mod text_list;
mod theme;
mod virtual_rows;
mod word_draw;

use self::bars::{render_dividers, render_statusline, render_tabline};
use self::cmdline::{cmdline_top_row, render_cmdline};
pub use self::cursor_float::{CursorFloatLayout, cursor_float_layout};
use self::cursor_float::{render_cursor_float, render_signature};
use self::debug_draw::render_debug;
pub use self::debug_draw::{debug_line_width, draw_debug_line};
pub use self::diagnostic_draw::{diagnostic_fg, diagnostic_sign};
use self::match_colors::MatchColors;
use self::message::render_messages;
use self::numbers::{format_cursor_pos, format_usize_to_buf};
pub(crate) use self::pane::invisible_colors;
use self::pane::{display_width_prefix, render_pane};
use self::pane_view::PaneView;
use self::substitute_preview::render_substitute_preview;
pub(crate) use self::theme::mix;
pub use self::theme::{
    BoxColors, ChatColors, DiagnosticBlocks, DiffTheme, FileIconKind, FileIconPalette, MapTheme,
    PluginColors, PluginRole, SyntaxPalette, SyntaxStyle, TablineTheme, UiTheme,
};

use std::borrow::Cow;
use std::collections::BTreeMap;

use ropey::RopeSlice;
use ruvi_core::buffer::LineEnding;
use ruvi_core::coords::{BufferRow, VisualRow};
use ruvi_core::diagnostics::{DiagnosticRow, DiagnosticSeverity};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{
    RenderSnapshot, TabClose, TabSnapshot, VirtualLine, VisualSelectionKind,
    VisualSelectionSnapshot, WindowOptions, tabline_visible,
};
use ruvi_core::file_lines::line_count;
use ruvi_core::highlight::HighlightGroup;
use ruvi_core::indent_guides::GuideColor;
use ruvi_core::layout::Rect;
use ruvi_core::statusline::StatuslineStyle;
use ruvi_core::todo_comments::{TodoKind, TodoRow};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ui::grid::{CellGrid, CellModifiers, CellStyle, Color, CursorShape};
use crate::ui::sanitize::{sanitize_char, sanitize_text};
use crate::ui::statusline::{GitCount, ModeKind, ModernInput, Role, modern_pieces};
use crate::ui::tabline::layout_tabline;

/// Computes the gutter column width (`signcolumn` + line numbers + fold markers)
/// for `line_count` and `options`.
#[must_use]
pub fn gutter_width(line_count: usize, options: &WindowOptions) -> u16 {
    let (sign_cols, num_cols, fold_cols) = gutter_parts(line_count, options);
    sign_cols.saturating_add(num_cols).saturating_add(fold_cols)
}

/// Widths of the gutter parts, left to right, like snacks.nvim's statuscolumn:
/// sign column (marks and signs, 2), line number (with a trailing space), and
/// fold markers (marker + Git sign + space, 3).
#[must_use]
pub fn gutter_parts(line_count: usize, options: &WindowOptions) -> (u16, u16, u16) {
    let sign_cols: u16 = if options.signcolumn { 2 } else { 0 };
    let fold_cols: u16 = if options.foldcolumn { 3 } else { 0 };
    let num_cols: u16 = if options.number || options.relativenumber {
        let digits = u16::try_from(line_count.max(1).ilog10() + 1).unwrap_or(6);
        digits.max(3) + 1
    } else {
        0
    };
    (sign_cols, num_cols, fold_cols)
}

/// Screen column offset of the fold marker inside the gutter, if any.
#[must_use]
pub fn fold_marker_offset(line_count: usize, options: &WindowOptions) -> Option<u16> {
    let (sign_cols, num_cols, fold_cols) = gutter_parts(line_count, options);
    (fold_cols > 0).then_some(sign_cols + num_cols)
}

/// Computes the editable text viewport `(cols, rows)` inside a terminal of `(term_cols, term_rows)`.
///
/// Matches the layout used by [`render_snapshot_to_grid`] so callers can synchronize
/// `EditorState::set_viewport` with rendering.
#[must_use]
pub fn viewport_text_size(
    term_cols: u16,
    term_rows: u16,
    line_count: usize,
    options: &WindowOptions,
) -> (u16, u16) {
    if term_cols == 0 || term_rows == 0 {
        return (0, 0);
    }

    let gutter = gutter_width(line_count, options).min(term_cols.saturating_sub(1));
    let text_cols = term_cols.saturating_sub(gutter).max(1);
    let reserved_bottom: u16 = if term_rows >= 3 {
        2
    } else {
        u16::from(term_rows == 2)
    };
    let text_rows = term_rows.saturating_sub(reserved_bottom).max(1);
    (text_cols, text_rows)
}

/// Renders an immutable [`RenderSnapshot`] into `grid` using `theme`.
///
/// Renders:
/// - Neovim-style tabline on row `0` per `showtabline` (default: with 2+ tabs)
/// - Single- or multi-window split panes clipped strictly to their [`Rect`] bounds
/// - Sign column and line numbers (`number` / `relativenumber`, blank on continuation rows)
/// - `cursorline`, Visual selection (`Char` / `Line` / `Block`), and diff row/filler/inline highlights
/// - `DisplayMap` visual rows with `breakindent` and horizontal `left_col` slicing
/// - `listchars` (`tab`, `trail`, `nbsp`) respecting `tabstop`
/// - Split dividers (`│` / `─`), active/inactive statuslines, command-line/status message, and floats
/// - Terminal cursor screen position and mode-dependent [`CursorShape`]
pub fn render_snapshot_to_grid(snapshot: &RenderSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    render_snapshot_with_panel(snapshot, grid, theme, |_| {});
}

/// [`render_snapshot_to_grid`], with `panel` drawing the panel beside the
/// windows ([`ruvi_core::side_panel`]) and what takes a window's place, such
/// as a chat. It comes after the windows and before all that goes over them,
/// such as messages, the command line and documentation. The grid's cursor is
/// then the text's, and `panel` may move or hide it.
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub fn render_snapshot_with_panel(
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    theme: &UiTheme,
    panel: impl FnOnce(&mut CellGrid),
) {
    grid.clear(theme.fg, theme.bg);
    let term_cols = grid.width();
    let term_rows = grid.height();
    if term_cols == 0 || term_rows == 0 {
        grid.set_cursor(None, CursorShape::Block);
        return;
    }

    let mut active_cursor_pos: Option<(u16, u16)> = None;
    let mut debug_cursor: Option<(u16, u16)> = None;
    let mut focused = None;

    let show_tabline = tabline_visible(snapshot.showtabline, snapshot.tabs.len(), term_rows);
    let beside = snapshot.side_panel || snapshot.debug.is_some();
    if !show_tabline && snapshot.windows.len() <= 1 && !beside {
        let lines = line_count(&snapshot.rope);
        let (_, text_rows) = viewport_text_size(term_cols, term_rows, lines, &snapshot.options);
        let pane_height = if term_rows >= 3 {
            text_rows.saturating_add(1)
        } else {
            text_rows
        };
        let rect = Rect {
            row: 0,
            col: 0,
            width: term_cols,
            height: pane_height.saturating_sub(snapshot.dock_rows),
        };
        let pane = PaneView::from_snapshot(snapshot, rect, snapshot.windows.first());
        active_cursor_pos = render_pane(&pane, snapshot, grid, theme);
        focused = Some(pane);
    } else {
        if show_tabline {
            render_tabline(&snapshot.tabs, &snapshot.tab_close, grid, theme);
        }

        if snapshot.windows.is_empty() {
            let top_row: u16 = u16::from(show_tabline);
            let cmd_rows: u16 = u16::from(term_rows >= 2);
            let pane_height = term_rows.saturating_sub(top_row + cmd_rows);
            let rect = Rect {
                row: top_row,
                col: 0,
                width: term_cols,
                height: pane_height,
            };
            let pane = PaneView::from_snapshot(snapshot, rect, None);
            active_cursor_pos = render_pane(&pane, snapshot, grid, theme);
            focused = Some(pane);
        } else {
            for win in &snapshot.windows {
                let pane = PaneView::from_window(win);
                let pos = render_pane(&pane, snapshot, grid, theme);
                if win.active {
                    active_cursor_pos = pos;
                    focused = Some(pane);
                }
            }
        }

        render_dividers(&snapshot.dividers, grid, theme);
        if let Some((view, areas)) = &snapshot.debug {
            debug_cursor = render_debug(view, *areas, grid, theme);
        }
    }
    // Terminal cursor position and mode-appropriate shape.
    let mode_upper = snapshot.mode.trim();
    let is_bar = mode_upper.eq_ignore_ascii_case("INSERT")
        || mode_upper.eq_ignore_ascii_case("COMMAND")
        || snapshot.cmdline.is_some();
    let shape = if is_bar && debug_cursor.is_none() {
        CursorShape::Bar
    } else {
        CursorShape::Block
    };
    grid.set_cursor(debug_cursor.or(active_cursor_pos), shape);
    panel(grid);
    let (under_pos, under_shape) = (grid.cursor_pos(), grid.cursor_shape());

    // Command line, confirm prompt, or status message on bottom row (when term_rows >= 2)
    let cmd_row = (term_rows >= 2).then(|| term_rows - 1);

    if let (Some(bottom_row), Some(pane)) = (cmd_row, focused) {
        let top = cmdline_top_row(snapshot.cmdline.as_ref(), grid.width(), bottom_row);
        render_substitute_preview(snapshot, &pane, grid, top, theme);
    }

    let mut cmd_cursor: Option<(u16, u16)> = None;
    let mut boxed_message = false;

    if let Some(row) = cmd_row {
        if let Some(cmd) = &snapshot.cmdline {
            cmd_cursor = Some(render_cmdline(cmd, grid, row, theme));
        } else {
            boxed_message = render_messages(snapshot, grid, row, theme);
        }
    }

    if let Some(progress) = &snapshot.progress {
        crate::ui::overlays::render_progress(progress, grid, theme);
    }

    if let Some(anchor) = active_cursor_pos {
        let float = snapshot.cursor_float.as_ref();
        let side = float.and_then(|float| render_cursor_float(float, anchor, grid, theme));
        if let Some(signature) = &snapshot.signature {
            render_signature(signature, anchor, side, grid, theme);
        }
    }

    // The dialog asks a question that blocks other keys, so it stays on top
    // and owns the terminal hardware cursor while open.
    if let Some(dialog) = &snapshot.dialog {
        crate::ui::render_dialog(dialog, grid, theme);
    } else if let Some(pos) = cmd_cursor {
        grid.set_cursor(Some(pos), CursorShape::Bar);
    } else {
        grid.set_cursor(under_pos.filter(|_| !boxed_message), under_shape);
    }
}

#[expect(clippy::too_many_arguments, reason = "grid span writer")]
fn write_span(
    grid: &mut CellGrid,
    row: u16,
    start_col: u16,
    max_col: u16,
    text: &str,
    fg: Color,
    bg: Color,
    modifiers: CellModifiers,
) -> u16 {
    let max_cols = usize::from(max_col.saturating_sub(start_col));
    let used = grid.write_text(
        row,
        start_col,
        max_cols,
        text,
        CellStyle::new(fg, bg, modifiers),
    );
    start_col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX))
}
