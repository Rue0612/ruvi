//! Viewport renderer, theme palette, and rounded floating box primitives.

mod bars;
mod cmdline;
mod cursor_float;
pub(crate) mod message;
mod pane;
mod pane_ranges;
mod substitute_preview;
mod theme;
mod virtual_rows;

use self::bars::{
    format_usize_to_buf, render_dividers, render_modern_statusline, render_pane_statusline,
    render_tabline,
};
use self::cmdline::{cmdline_top_row, render_cmdline};
use self::cursor_float::render_cursor_float;
use self::message::render_messages;
pub(crate) use self::pane::invisible_colors;
use self::pane::{display_width_prefix, render_pane};
use self::substitute_preview::render_substitute_preview;
pub use self::theme::{
    ChatColors, DiffTheme, FileIconKind, FileIconPalette, MapTheme, PluginColors, PluginRole,
    SyntaxPalette, SyntaxStyle, TablineTheme, UiTheme,
};
use self::virtual_rows::Between;

use std::borrow::Cow;
use std::collections::BTreeMap;

use ropey::RopeSlice;
use ruvi_core::buffer::LineEnding;
use ruvi_core::coords::{BufferRow, CharIdx, DisplayCol, VisualPoint, VisualRow};
use ruvi_core::diagnostics::{DiagnosticRow, DiagnosticSeverity};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::display_map::DisplayMap;
use ruvi_core::editor::{
    RenderSnapshot, TabClose, TabSnapshot, VirtualLine, VisualSelectionKind,
    VisualSelectionSnapshot, WindowOptions, tabline_visible,
};
use ruvi_core::highlight::{HighlightGroup, RowHighlights};
use ruvi_core::indent_guides::{GuideColor, GuideRow};
use ruvi_core::layout::Rect;
use ruvi_core::statusline::{StatuslineSettings, StatuslineStyle};
use ruvi_core::todo_comments::{TodoKind, TodoRow};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ui::grid::{CellGrid, CellModifiers, Color, CursorShape};
use crate::ui::sanitize::{sanitize_char, sanitize_text};
use crate::ui::statusline::{ModeKind, ModernInput, Role, modern_pieces};
use crate::ui::tabline::{TabSpan, layout_tabline};

/// Computes the gutter column width (`signcolumn` + line numbers + fold markers)
/// for `line_count` and `options`.
#[must_use]
pub fn gutter_width(line_count: usize, options: &WindowOptions) -> u16 {
    let (sign_cols, num_cols, fold_cols) = gutter_parts(line_count, options);
    sign_cols.saturating_add(num_cols).saturating_add(fold_cols)
}

/// Widths of the gutter parts, left to right, like snacks.nvim's statuscolumn:
/// sign column (marks and signs, 2), line number (with a trailing space), and
/// fold markers (marker + space, 2).
#[must_use]
pub fn gutter_parts(line_count: usize, options: &WindowOptions) -> (u16, u16, u16) {
    let sign_cols: u16 = if options.signcolumn { 2 } else { 0 };
    let fold_cols: u16 = if options.foldcolumn { 2 } else { 0 };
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

/// Draws a rounded-corner border box (`╭ ─ ╮ │ ╰ ╯`) and clears its interior to `bg`.
///
/// Any unsafe control characters in `title` are stripped by the sanitizer. Out-of-bounds
/// coordinates are clipped safely to `grid` dimensions.
#[expect(clippy::too_many_arguments, reason = "box drawing primitive")]
pub fn draw_rounded_box(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    width: u16,
    height: u16,
    title: Option<&str>,
    border_fg: Color,
    bg: Color,
) {
    if width < 2 || height < 2 || row >= grid.height() || col >= grid.width() {
        return;
    }

    let right = col.saturating_add(width - 1);
    let bottom = row.saturating_add(height - 1);

    // Clear interior
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        for c in (col + 1)..right {
            if c >= grid.width() {
                break;
            }
            grid.set_cell_with_char(r, c, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }

    // Corners
    grid.set_cell_with_char(row, col, '╭', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(row, right, '╮', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, col, '╰', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, right, '╯', border_fg, bg, None, CellModifiers::NONE);

    // Horizontal borders
    for c in (col + 1)..right {
        if c >= grid.width() {
            break;
        }
        grid.set_cell_with_char(row, c, '─', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(bottom, c, '─', border_fg, bg, None, CellModifiers::NONE);
    }

    // Vertical borders
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        grid.set_cell_with_char(r, col, '│', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(r, right, '│', border_fg, bg, None, CellModifiers::NONE);
    }

    // Optional sanitized title on top border
    if let Some(raw_title) = title
        && width >= 4
    {
        let clean = sanitize_text(raw_title);
        let max_title_cols = usize::from(width - 4);
        let mut cur_col = col + 2;
        let mut used = 0usize;
        let mut wrote_any = false;
        for g in clean.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if used + gw > max_title_cols || cur_col >= right {
                break;
            }
            if gw == 2 && cur_col + 1 >= right {
                break;
            }
            if !wrote_any {
                grid.set_cell_with_char(
                    row,
                    col + 1,
                    ' ',
                    border_fg,
                    bg,
                    None,
                    CellModifiers::NONE,
                );
                wrote_any = true;
            }
            grid.set_cell(row, cur_col, g, border_fg, bg, None, CellModifiers::BOLD);
            if gw == 2 {
                grid.set_continuation(row, cur_col + 1, border_fg, bg, None, CellModifiers::BOLD);
            }
            cur_col = cur_col.saturating_add(u16::try_from(gw).unwrap_or(1));
            used += gw;
        }
        if wrote_any && cur_col < right {
            grid.set_cell_with_char(row, cur_col, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }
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
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub fn render_snapshot_to_grid(snapshot: &RenderSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    grid.clear(theme.fg, theme.bg);
    let term_cols = grid.width();
    let term_rows = grid.height();
    if term_cols == 0 || term_rows == 0 {
        grid.set_cursor(None, CursorShape::Block);
        return;
    }

    let mut active_cursor_pos: Option<(u16, u16)> = None;

    let show_tabline = tabline_visible(snapshot.showtabline, snapshot.tabs.len(), term_rows);
    if !show_tabline && snapshot.windows.len() <= 1 {
        let line_count = snapshot.rope.len_lines().max(1);
        let (_, text_rows) =
            viewport_text_size(term_cols, term_rows, line_count, &snapshot.options);
        let pane_height = if term_rows >= 3 {
            text_rows.saturating_add(1)
        } else {
            text_rows
        };
        let win0 = snapshot.windows.first();
        let pane = PaneView {
            rect: Rect {
                row: 0,
                col: 0,
                width: term_cols,
                height: pane_height.saturating_sub(snapshot.dock_rows),
            },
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
            view: snapshot.view,
            active: true,
            diff_highlights: win0.map(|w| &w.diff_highlights),
            diff_inline: win0.map(|w| &w.diff_inline),
            between: win0.map_or(Between::NONE, Between::of),
            search_highlights: win0.map(|w| &w.search_highlights),
            search_match_count: win0.and_then(|w| w.search_match_count),
            yank_highlights: win0.map(|w| &w.yank_highlights),
            current_search_match: win0.and_then(|w| w.current_search_match),
            syntax_highlights: win0.map(|w| &w.syntax_highlights),
            fold_markers: win0.map(|w| &w.fold_markers),
            mark_signs: win0.map(|w| &w.mark_signs),
            indent_guides: win0.map(|w| &w.indent_guides),
            todo_comments: win0.map(|w| &w.todo_comments),
            diagnostics: win0.map(|w| &w.diagnostics),
            diagnostic_counts: win0.map_or([0; 4], |w| w.diagnostic_counts),
            filetype: win0.and_then(|w| w.filetype.as_deref()),
            line_ending: win0.map_or(LineEnding::Lf, |w| w.line_ending),
        };
        active_cursor_pos = render_pane(&pane, snapshot, grid, theme);
    } else {
        if show_tabline {
            render_tabline(&snapshot.tabs, &snapshot.tab_close, grid, theme);
        }

        if snapshot.windows.is_empty() {
            let top_row: u16 = u16::from(show_tabline);
            let cmd_rows: u16 = u16::from(term_rows >= 2);
            let pane_height = term_rows.saturating_sub(top_row + cmd_rows);
            let pane = PaneView {
                rect: Rect {
                    row: top_row,
                    col: 0,
                    width: term_cols,
                    height: pane_height,
                },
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
                view: snapshot.view,
                active: true,
                diff_highlights: None,
                diff_inline: None,
                between: Between::NONE,
                search_highlights: None,
                search_match_count: None,
                yank_highlights: None,
                current_search_match: None,
                syntax_highlights: None,
                fold_markers: None,
                mark_signs: None,
                indent_guides: None,
                todo_comments: None,
                diagnostics: None,
                diagnostic_counts: [0; 4],
                filetype: None,
                line_ending: LineEnding::Lf,
            };
            active_cursor_pos = render_pane(&pane, snapshot, grid, theme);
        } else {
            for win in &snapshot.windows {
                let pane = PaneView {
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
                    view: win.view,
                    active: win.active,
                    diff_highlights: Some(&win.diff_highlights),
                    diff_inline: Some(&win.diff_inline),
                    between: Between::of(win),
                    search_highlights: Some(&win.search_highlights),
                    search_match_count: win.search_match_count,
                    yank_highlights: Some(&win.yank_highlights),
                    current_search_match: win.current_search_match,
                    syntax_highlights: Some(&win.syntax_highlights),
                    fold_markers: Some(&win.fold_markers),
                    mark_signs: Some(&win.mark_signs),
                    indent_guides: Some(&win.indent_guides),
                    todo_comments: Some(&win.todo_comments),
                    diagnostics: Some(&win.diagnostics),
                    diagnostic_counts: win.diagnostic_counts,
                    filetype: win.filetype.as_deref(),
                    line_ending: win.line_ending,
                };
                let pos = render_pane(&pane, snapshot, grid, theme);
                if win.active {
                    active_cursor_pos = pos;
                }
            }
        }

        render_dividers(&snapshot.dividers, grid, theme);
    }

    // Command line, confirm prompt, or status message on bottom row (when term_rows >= 2)
    let cmd_row = (term_rows >= 2).then(|| term_rows - 1);

    if let (Some(preview), Some(bottom_row)) = (&snapshot.substitute_preview, cmd_row)
        && term_rows >= 3
    {
        let top = cmdline_top_row(snapshot.cmdline.as_ref(), grid.width(), bottom_row);
        render_substitute_preview(preview, grid, top, theme);
    }

    let mut cmd_cursor: Option<(u16, u16)> = None;

    if let Some(row) = cmd_row {
        if let Some(cmd) = &snapshot.cmdline {
            cmd_cursor = Some(render_cmdline(cmd, grid, row, theme));
        } else {
            cmd_cursor = render_messages(snapshot, grid, row, theme);
        }
    }

    // Floating windows
    for float in &snapshot.floats {
        draw_rounded_box(
            grid,
            float.row,
            float.col,
            float.width,
            float.height,
            float.title.as_deref(),
            theme.float_border_fg,
            theme.float_bg,
        );
        if float.width >= 3 && float.height >= 3 {
            let max_lines = usize::from(float.height - 2);
            let max_cols = usize::from(float.width - 2);
            for (idx, line) in float.lines.iter().take(max_lines).enumerate() {
                let r = float
                    .row
                    .saturating_add(1 + u16::try_from(idx).unwrap_or(0));
                if r >= grid.height() {
                    break;
                }
                let clean = sanitize_text(line);
                let mut col_offset = 0usize;
                for g in clean.graphemes(true) {
                    let gw = UnicodeWidthStr::width(g);
                    if gw == 0 {
                        continue;
                    }
                    if col_offset + gw > max_cols {
                        break;
                    }
                    let c = float
                        .col
                        .saturating_add(1 + u16::try_from(col_offset).unwrap_or(0));
                    if c >= grid.width() || (gw == 2 && c + 1 >= grid.width()) {
                        break;
                    }
                    grid.set_cell(
                        r,
                        c,
                        g,
                        theme.float_fg,
                        theme.float_bg,
                        None,
                        CellModifiers::NONE,
                    );
                    if gw == 2 {
                        grid.set_continuation(
                            r,
                            c + 1,
                            theme.float_fg,
                            theme.float_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                    col_offset += gw;
                }
            }
        }
    }

    if let Some(progress) = &snapshot.progress {
        crate::ui::overlays::render_progress(progress, grid, theme);
    }

    if let (Some(float), Some(anchor)) = (&snapshot.cursor_float, active_cursor_pos) {
        render_cursor_float(float, anchor, grid, theme);
    }

    // The dialog asks a question that blocks other keys, so it stays on top.
    if let Some(dialog) = &snapshot.dialog {
        crate::ui::render_dialog(dialog, grid, theme);
    }

    // Terminal cursor position and mode-appropriate shape
    let mode_upper = snapshot.mode.trim();
    let shape = if mode_upper.eq_ignore_ascii_case("INSERT")
        || mode_upper.eq_ignore_ascii_case("COMMAND")
        || snapshot.cmdline.is_some()
    {
        CursorShape::Bar
    } else {
        CursorShape::Block
    };

    if let Some(pos) = cmd_cursor {
        grid.set_cursor(Some(pos), CursorShape::Bar);
    } else {
        grid.set_cursor(active_cursor_pos, shape);
    }
}

struct PaneView<'a> {
    rect: Rect,
    rope: &'a ropey::Rope,
    display_map: &'a DisplayMap,
    top_visual_row: VisualRow,
    left_col: DisplayCol,
    cursor: (BufferRow, CharIdx, VisualPoint),
    options: &'a WindowOptions,
    dirty: bool,
    readonly: bool,
    truncated: bool,
    large_file_guard: bool,
    binary_guard: bool,
    encoding_lossy: bool,
    file_name: Option<&'a str>,
    view: bool,
    active: bool,
    diff_highlights: Option<&'a BTreeMap<BufferRow, DiffRowKind>>,
    diff_inline: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    between: Between<'a>,
    search_highlights: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    search_match_count: Option<(usize, usize)>,
    yank_highlights: Option<&'a BTreeMap<BufferRow, Vec<(usize, usize)>>>,
    current_search_match: Option<(BufferRow, usize, usize)>,
    syntax_highlights: Option<&'a BTreeMap<BufferRow, RowHighlights>>,
    fold_markers: Option<&'a BTreeMap<BufferRow, bool>>,
    mark_signs: Option<&'a BTreeMap<BufferRow, char>>,
    indent_guides: Option<&'a BTreeMap<BufferRow, GuideRow>>,
    todo_comments: Option<&'a BTreeMap<BufferRow, TodoRow>>,
    diagnostics: Option<&'a BTreeMap<BufferRow, DiagnosticRow>>,
    diagnostic_counts: [usize; 4],
    filetype: Option<&'a str>,
    line_ending: LineEnding,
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
    let mut col = start_col;
    for g in text.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if col.saturating_add(u16::try_from(gw).unwrap_or(1)) > max_col {
            break;
        }
        grid.set_cell(row, col, g, fg, bg, None, modifiers);
        if gw == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, modifiers);
        }
        col = col.saturating_add(u16::try_from(gw).unwrap_or(1));
    }
    col
}
