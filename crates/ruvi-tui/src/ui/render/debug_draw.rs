//! Draws the debugger's panel, the program's output and the debugger's part
//! of the statusline ([`ruvi_core::debug_view`]).

use ruvi_core::debug_view::{DebugAreas, DebugInk, DebugLine, DebugView, OutputKind};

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
        DebugInk::Faint => (theme.debug.faint, CellModifiers::NONE),
        DebugInk::Value => (theme.debug.value, CellModifiers::NONE),
        DebugInk::Changed => (theme.debug.changed, CellModifiers::BOLD),
        DebugInk::Breakpoint(kind) => (
            theme.debug.sign_fg(kind, theme.debug.faint),
            CellModifiers::NONE,
        ),
    }
}

pub(super) fn render_debug(
    view: &DebugView,
    areas: DebugAreas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let mut cursor = None;
    if let (Some(area), Some(lines)) = (areas.panel, &view.panel) {
        cursor = draw_panel(view, lines, area, grid, theme);
    }
    if let Some(area) = areas.output
        && let Some(pos) = draw_output(view, area, grid, theme)
    {
        cursor = Some(pos);
    }
    cursor
}

fn draw_panel(
    view: &DebugView,
    lines: &[DebugLine],
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let end = area.col + area.width - 1;
    let shown = lines.iter().enumerate().skip(view.panel_top);
    let mut shown = shown.map(Some).chain(std::iter::repeat(None));
    let mut cursor = None;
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
        let fill = if selected {
            CellModifiers::MARKED
        } else {
            CellModifiers::NONE
        };
        for col in area.col..end {
            grid.set_cell_with_char(row, col, ' ', theme.fg, bg, None, fill);
        }
        let style = CellModifiers::NONE;
        grid.set_cell_with_char(row, end, '│', theme.divider_fg, theme.bg, None, style);
        if let Some((_, line)) = line {
            let look = BlockRow::plain(bg);
            draw_debug_line(line, (row, area.col, end), look, selected, grid, theme);
        }
        if selected {
            cursor = Some((row, area.col));
        }
    }
    if let Some(pos) = cursor {
        grid.set_cursor(Some(pos), CursorShape::Block);
    }
    cursor
}

/// The columns that the left part of `line` takes.
#[must_use]
pub fn debug_line_width(line: &DebugLine) -> usize {
    let texts = line.pieces.iter().map(|(_, text)| sanitize_text(text));
    texts.map(|text| text.width()).sum()
}

/// Draws `line` on `row`, from the column `start` to before `end`, in the
/// colors of `look`. When `selected` is `true`, left pieces and right metadata
/// receive `CellModifiers::MARKED` so selection remains legible under `NO_COLOR`.
pub fn draw_debug_line(
    line: &DebugLine,
    (row, start, end): (u16, u16, u16),
    look: BlockRow,
    selected: bool,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let selected = selected || look.is_selected();
    let bg = look.bg;
    let right = sanitize_text(&line.right);
    let width = u16::try_from(right.width()).unwrap_or(u16::MAX);
    // Never more than half of the line: its name matters more.
    let width = width.min((end - start) / 2);
    let mut limit = end;
    if width > 0 {
        let at = end - 1 - width;
        let fg = look.fg(theme.debug.faint);
        let mut style = look.weight(CellModifiers::NONE);
        if line.current {
            style |= CellModifiers::BOLD;
        }
        if selected {
            style |= CellModifiers::BOLD | CellModifiers::MARKED;
        }
        write_span(grid, row, at, end - 1, &right, fg, bg, style);
        limit = at - 1;
    }
    let mut col = start;
    for (ink, text) in &line.pieces {
        let (fg, mut style) = ink_fg(*ink, theme);
        if line.current {
            style |= CellModifiers::BOLD;
        }
        // The selected row, which shows without colors too.
        if selected {
            style |= CellModifiers::BOLD | CellModifiers::MARKED;
        }
        let fg = look.fg(fg);
        col = write_span(grid, row, col, limit, text, fg, bg, style);
    }
}

fn output_title(view: &DebugView) -> Cow<'static, str> {
    match (view.output_focused, view.output_scroll_up) {
        (false, 0) => Cow::Borrowed(OUTPUT_TITLE),
        (true, 0) => Cow::Borrowed(" ▸ Output [focused] "),
        (false, up) => Cow::Owned(format!(" Output (+{up}) ")),
        (true, up) => Cow::Owned(format!(" ▸ Output [focused] (+{up}) ")),
    }
}

fn draw_output(
    view: &DebugView,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let end = area.col + area.width;
    let none = CellModifiers::NONE;
    for col in area.col..end {
        grid.set_cell_with_char(area.row, col, '─', theme.divider_fg, theme.bg, None, none);
        for row in area.row + 1..area.row + area.height {
            grid.set_cell_with_char(row, col, ' ', theme.fg, theme.bg, None, none);
        }
    }
    let title = output_title(view);
    let title_col = area.col + OUTPUT_PAD;
    let title_style = if view.output_focused {
        CellModifiers::BOLD | CellModifiers::MARKED
    } else {
        CellModifiers::BOLD
    };
    write_span(
        grid,
        area.row,
        title_col,
        end,
        &title,
        theme.float_border_fg,
        theme.bg,
        title_style,
    );

    let rows = usize::from(area.height - 1);
    let first = view.output.len().saturating_sub(rows);
    for (row, line) in (area.row + 1..).zip(&view.output[first..]) {
        let fg = match line.kind {
            OutputKind::Program => theme.fg,
            OutputKind::Error => theme.diagnostic_error_fg,
            OutputKind::Debugger => theme.debug.log,
            OutputKind::Build => theme.debug.faint,
        };
        let col = area.col + OUTPUT_PAD;
        write_span(grid, row, col, end, &line.text, fg, theme.bg, none);
    }
    let cursor = (view.output_focused && title_col < end).then_some((area.row, title_col));
    if let Some(pos) = cursor {
        grid.set_cursor(Some(pos), CursorShape::Block);
    }
    cursor
}

impl UiTheme {
    /// Foreground and background of the active debug badge on the statusline.
    #[must_use]
    pub fn debug_badge_colors(&self) -> (Color, Color) {
        self.block(self.debug.log)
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
    let (fg, bg) = theme.debug_badge_colors();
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
