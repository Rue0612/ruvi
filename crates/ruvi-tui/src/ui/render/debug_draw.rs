//! Draws the debugger's panel, the program's output and the debugger's part
//! of the statusline ([`ruvi_core::debug_view`]).

use ruvi_core::debug_view::{DebugAreas, DebugInk, DebugLine, DebugView, OutputKind, OutputView};

use super::*;
use crate::ui::block_row::BlockRow;

const OUTPUT_TITLE: &str = " Output ";
const BADGE: &str = " Debug ";
/// Columns from the output's edge to its text.
const OUTPUT_PAD: u16 = 1;

pub(super) const fn ink_fg(ink: DebugInk, theme: &UiTheme) -> (Color, CellModifiers) {
    match ink {
        DebugInk::Heading => (theme.float_border_fg, CellModifiers::BOLD),
        DebugInk::Group => (theme.debug.log, CellModifiers::NONE),
        DebugInk::Plain => (theme.fg, CellModifiers::NONE),
        DebugInk::Faint => (theme.gutter_fg, CellModifiers::NONE),
        DebugInk::Value => (theme.debug.value, CellModifiers::NONE),
        DebugInk::Changed => (theme.debug.changed, CellModifiers::BOLD),
        DebugInk::Breakpoint(kind) => (
            theme.debug.sign_fg(kind, theme.gutter_fg),
            CellModifiers::NONE,
        ),
    }
}

pub(super) fn render_debug(
    view: &DebugView,
    areas: DebugAreas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if let (Some(area), Some(lines)) = (areas.panel, &view.panel) {
        draw_panel(view, lines, area, grid, theme);
    }
    if let Some(area) = areas.output {
        draw_output(view, area, grid, theme);
    }
}

fn draw_panel(
    view: &DebugView,
    lines: &[DebugLine],
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let end = area.col + area.width - 1;
    let shown = lines.iter().enumerate().skip(view.panel_top);
    let mut shown = shown.map(Some).chain(std::iter::repeat(None));
    for row in area.row..area.row + area.height {
        let line = shown.next().flatten();
        let selected = line.is_some_and(|(at, _)| view.selected == Some(at));
        let current = line.is_some_and(|(_, line)| line.current);
        let bg = if selected {
            theme.visual_bg
        } else if current {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        for col in area.col..end {
            grid.set_cell_with_char(row, col, ' ', theme.fg, bg, None, CellModifiers::NONE);
        }
        let style = CellModifiers::NONE;
        grid.set_cell_with_char(row, end, '│', theme.divider_fg, theme.bg, None, style);
        if let Some((_, line)) = line {
            let look = BlockRow::plain(bg);
            draw_debug_line(line, (row, area.col, end), look, grid, theme);
        }
    }
}

/// The columns that the left part of `line` takes.
#[must_use]
pub fn debug_line_width(line: &DebugLine) -> usize {
    let texts = line.pieces.iter().map(|(_, text)| sanitize_text(text));
    texts.map(|text| text.width()).sum()
}

/// The display width of one sanitized output line, in terminal columns.
#[must_use]
pub fn output_line_width(text: &str) -> usize {
    sanitize_text(text).width()
}

/// Draws `line` on `row`, from the column `start` to before `end`, in the
/// colors of `look`.
pub fn draw_debug_line(
    line: &DebugLine,
    (row, start, end): (u16, u16, u16),
    look: BlockRow,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let bg = look.bg;
    let right = sanitize_text(&line.right);
    let width = u16::try_from(right.width()).unwrap_or(u16::MAX);
    // Never more than half of the line: its name matters more.
    let width = width.min((end - start) / 2);
    let mut limit = end;
    if width > 0 {
        let at = end - 1 - width;
        let fg = look.fg(theme.gutter_fg);
        let style = look.weight(CellModifiers::NONE);
        write_span(grid, row, at, end - 1, &right, fg, bg, style);
        limit = at - 1;
    }
    let mut col = start;
    for (ink, text) in &line.pieces {
        let (fg, mut style) = ink_fg(*ink, theme);
        if line.current {
            style |= CellModifiers::BOLD;
        }
        // The selected row of a window, which shows without colors too.
        if look.is_selected() {
            style |= CellModifiers::BOLD | CellModifiers::MARKED;
        }
        let fg = look.fg(fg);
        col = write_span(grid, row, col, limit, &sanitize_text(text), fg, bg, style);
    }
}

const fn output_fg(kind: OutputKind, theme: &UiTheme) -> Color {
    match kind {
        OutputKind::Program => theme.fg,
        OutputKind::Error => theme.diagnostic_error_fg,
        OutputKind::Debugger => theme.debug.log,
        OutputKind::Build => theme.gutter_fg,
    }
}

fn output_indicator(meta: OutputView) -> String {
    let mut parts = Vec::new();
    match (meta.hidden_above > 0, meta.hidden_below > 0) {
        (true, true) => parts.push(format!("↑{} ↓{}", meta.hidden_above, meta.hidden_below)),
        (true, false) => parts.push(format!("↑{}", meta.hidden_above)),
        (false, true) => parts.push(format!("↓{}", meta.hidden_below)),
        (false, false) => {}
    }
    if !meta.wrap {
        if meta.horizontal_offset > 0 {
            parts.push(format!("nowrap +{}", meta.horizontal_offset));
        } else {
            parts.push("nowrap".to_owned());
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {} ", parts.join(" · "))
    }
}

fn wrap_slices(text: &str, width: usize) -> Vec<&str> {
    if text.is_empty() || width == 0 {
        return vec![""];
    }
    let mut out = Vec::new();
    let mut start = 0;
    let mut col = 0;
    for (idx, g) in text.grapheme_indices(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if col > 0 && col + gw > width {
            out.push(&text[start..idx]);
            start = idx;
            col = gw;
        } else {
            col += gw;
        }
    }
    out.push(&text[start..]);
    out
}

fn slice_from_col(text: &str, skip_cols: usize) -> (&str, u16) {
    if skip_cols == 0 {
        return (text, 0);
    }
    let mut col = 0;
    for (idx, g) in text.grapheme_indices(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if col >= skip_cols {
            let pad = u16::try_from(col - skip_cols).unwrap_or(0);
            return (&text[idx..], pad);
        }
        if col + gw > skip_cols {
            let pad = u16::try_from(col + gw - skip_cols).unwrap_or(0);
            return (&text[idx + g.len()..], pad);
        }
        col += gw;
    }
    ("", 0)
}

fn draw_output_header(meta: OutputView, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    let end = area.col + area.width;
    let rule_fg = if meta.focused {
        theme.float_border_fg
    } else {
        theme.divider_fg
    };
    for col in area.col..end {
        grid.set_cell_with_char(
            area.row,
            col,
            '─',
            rule_fg,
            theme.bg,
            None,
            CellModifiers::NONE,
        );
    }
    let (title_fg, title_bg) = if meta.focused {
        (theme.statusline_mode_fg, theme.float_border_fg)
    } else {
        (theme.float_border_fg, theme.bg)
    };
    let title_col = area.col.saturating_add(OUTPUT_PAD).min(end);
    let title_end = write_span(
        grid,
        area.row,
        title_col,
        end,
        OUTPUT_TITLE,
        title_fg,
        title_bg,
        CellModifiers::BOLD,
    );
    let indicator = output_indicator(meta);
    if indicator.is_empty() {
        return;
    }
    let ind_width = u16::try_from(indicator.width()).unwrap_or(u16::MAX);
    let right_end = end.saturating_sub(OUTPUT_PAD);
    if right_end > title_end.saturating_add(ind_width) {
        let ind_col = right_end - ind_width;
        let (ind_fg, ind_style) = if meta.focused {
            (theme.float_border_fg, CellModifiers::BOLD)
        } else {
            (theme.gutter_fg, CellModifiers::NONE)
        };
        write_span(
            grid, area.row, ind_col, right_end, &indicator, ind_fg, theme.bg, ind_style,
        );
    }
}

fn draw_output(view: &DebugView, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    let end = area.col + area.width;
    let none = CellModifiers::NONE;
    for col in area.col..end {
        for row in area.row + 1..area.row + area.height {
            grid.set_cell_with_char(row, col, ' ', theme.fg, theme.bg, None, none);
        }
    }
    draw_output_header(view.output_view, area, grid, theme);

    if area.height <= 1 || area.width <= OUTPUT_PAD {
        return;
    }
    let rows = usize::from(area.height - 1);
    let col = area.col + OUTPUT_PAD;
    let text_width = usize::from(end - col);

    if view.output_view.wrap {
        let mut visual: Vec<(Color, String)> = Vec::new();
        for line in &view.output {
            let fg = output_fg(line.kind, theme);
            let sanitized = sanitize_text(&line.text);
            for seg in wrap_slices(&sanitized, text_width) {
                visual.push((fg, seg.to_owned()));
            }
        }
        let slice = if view.output_view.hidden_above == 0 && view.output_view.hidden_below > 0 {
            &visual[..visual.len().min(rows)]
        } else {
            let first = visual.len().saturating_sub(rows);
            &visual[first..]
        };
        for (row, (fg, seg)) in (area.row + 1..).zip(slice) {
            write_span(grid, row, col, end, seg, *fg, theme.bg, none);
        }
    } else {
        let first = view.output.len().saturating_sub(rows);
        for (row, line) in (area.row + 1..).zip(&view.output[first..]) {
            let fg = output_fg(line.kind, theme);
            let sanitized = sanitize_text(&line.text);
            let (slice, pad) = slice_from_col(&sanitized, view.output_view.horizontal_offset);
            let start = col.saturating_add(pad);
            if start < end {
                write_span(grid, row, start, end, slice, fg, theme.bg, none);
            }
        }
    }
}

/// Draws the badge that says a debug session runs at the right end of the
/// statusline from `start` to `end` on `row`. Returns where the rest of the
/// statusline ends.
pub(super) fn draw_debug_badge(
    grid: &mut CellGrid,
    row: u16,
    (start, end): (u16, u16),
    theme: &UiTheme,
) -> u16 {
    let width = u16::try_from(BADGE.len()).unwrap_or(0);
    if end - start <= width {
        return end;
    }
    let (fg, bg) = (theme.statusline_mode_fg, theme.debug.log);
    write_span(
        grid,
        row,
        end - width,
        end,
        BADGE,
        fg,
        bg,
        CellModifiers::BOLD,
    );
    end - width
}
