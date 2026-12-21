//! Bird's-eye box-drawing flowchart renderer and screen hit-testing for `Map` mode.

use ruvi_core::flow::{FlowMapEdgeLine, FlowMapNodeBox, FlowSnapshot, FlowViewMode};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, draw_rounded_box};
use crate::ui::sanitize::sanitize_text;

use super::layers::{
    FlowMapHit, build_map_footer, filter_bar_width, hit_test_filter_bar, map_footer_width,
    render_filter_bar, style_color,
};
use super::{
    BORDER, MIN_OVERLAY_COLS, MIN_OVERLAY_ROWS, PADDING, RESERVED_BOTTOM_ROWS, kind_color,
    put_spans, truncate_display,
};

const MAP_MAX_PERCENT: u16 = 92;
const MAP_MIN_INNER_WIDTH: usize = 44;
const MAP_TITLE_PADDING: usize = 4;
const PERCENT_FULL: u16 = 100;
const MAP_FOOTER_ROWS: u16 = 1;
const MAP_FILTER_BAR_ROWS: u16 = 1;

#[derive(Clone, Copy)]
struct CellStyle {
    fg: Color,
    bg: Color,
    mods: CellModifiers,
}

#[derive(Clone, Copy, Debug)]
struct MapViewport {
    top: u16,
    left: u16,
    width: u16,
    height: u16,
    filter_row: Option<u16>,
    inner_top: u16,
    inner_left: u16,
    inner_w: usize,
    inner_h: usize,
    scroll_x: usize,
    scroll_y: usize,
}

/// Maps a terminal screen click `(col, row)` in `Map` mode to the clicked node id.
#[must_use]
pub fn hit_test_flow_map(
    snapshot: &FlowSnapshot,
    cols: u16,
    rows: u16,
    col: u16,
    row: u16,
) -> Option<&str> {
    match hit_test_flow_map_target(snapshot, cols, rows, col, row) {
        Some(FlowMapHit::Node(id)) => Some(id),
        _ => None,
    }
}

/// Maps a terminal screen click `(col, row)` in `Map` mode to either a filter
/// pill in the top bar or a node box in the flowchart canvas.
#[must_use]
pub fn hit_test_flow_map_target(
    snapshot: &FlowSnapshot,
    cols: u16,
    rows: u16,
    col: u16,
    row: u16,
) -> Option<FlowMapHit<'_>> {
    if snapshot.mode != FlowViewMode::Map {
        return None;
    }
    let vp = map_viewport(snapshot, cols, rows)?;
    let rel_x = usize::from(col.checked_sub(vp.inner_left)?);
    if rel_x >= vp.inner_w {
        return None;
    }
    if vp.filter_row == Some(row) {
        return hit_test_filter_bar(snapshot, rel_x, vp.inner_w);
    }
    let rel_y = usize::from(row.checked_sub(vp.inner_top)?);
    if rel_y >= vp.inner_h {
        return None;
    }
    snapshot
        .map
        .hit_test(rel_x + vp.scroll_x, rel_y + vp.scroll_y)
        .map(FlowMapHit::Node)
}

fn map_title(snapshot: &FlowSnapshot) -> String {
    format!("{} [Map]", snapshot.display_title())
}

fn map_viewport(snapshot: &FlowSnapshot, cols: u16, rows: u16) -> Option<MapViewport> {
    let usable = rows.saturating_sub(RESERVED_BOTTOM_ROWS);
    if cols < MIN_OVERLAY_COLS || usable < MIN_OVERLAY_ROWS {
        return None;
    }
    let scale = |total: u16, min: u16| -> u16 {
        let scaled = u32::from(total) * u32::from(MAP_MAX_PERCENT) / u32::from(PERCENT_FULL);
        u16::try_from(scaled).unwrap_or(total).max(min).min(total)
    };
    let max_w = scale(cols, MIN_OVERLAY_COLS);
    let max_h = scale(usable, MIN_OVERLAY_ROWS);
    let title_w = UnicodeWidthStr::width(map_title(snapshot).as_str()) + MAP_TITLE_PADDING;
    let content_w = snapshot
        .map
        .width
        .max(title_w)
        .max(filter_bar_width(snapshot))
        .max(map_footer_width(snapshot))
        .max(MAP_MIN_INNER_WIDTH);
    let want_w = u16::try_from(content_w)
        .unwrap_or(max_w)
        .saturating_add(BORDER + PADDING * 2);
    let filter_rows = if snapshot.filters.is_empty() {
        0
    } else {
        MAP_FILTER_BAR_ROWS
    };
    let want_h = u16::try_from(snapshot.map.height)
        .unwrap_or(max_h)
        .saturating_add(BORDER + MAP_FOOTER_ROWS + filter_rows + 1);
    let width = want_w.clamp(MIN_OVERLAY_COLS.min(max_w), max_w);
    let height = want_h.clamp(MIN_OVERLAY_ROWS.min(max_h), max_h);
    let top = usable.saturating_sub(height) / 2;
    let left = cols.saturating_sub(width) / 2;
    let inner_w = usize::from(width.saturating_sub(BORDER + PADDING * 2)).max(1);
    let inner_h = usize::from(height.saturating_sub(BORDER + MAP_FOOTER_ROWS + filter_rows)).max(1);
    let (scroll_x, scroll_y) = snapshot
        .map
        .boxes
        .iter()
        .find(|b| b.selected)
        .map_or((0, 0), |b| {
            (
                (b.x + b.width).saturating_sub(inner_w),
                (b.y + b.height).saturating_sub(inner_h),
            )
        });
    let filter_row = (filter_rows > 0).then_some(top + 1);
    Some(MapViewport {
        top,
        left,
        width,
        height,
        filter_row,
        inner_top: top + 1 + filter_rows,
        inner_left: left + 1 + PADDING,
        inner_w,
        inner_h,
        scroll_x,
        scroll_y,
    })
}

pub(super) fn render_map_overlay(snapshot: &FlowSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(vp) = map_viewport(snapshot, grid.width(), grid.height()) else {
        return;
    };
    let title = map_title(snapshot);
    draw_rounded_box(
        grid,
        vp.top,
        vp.left,
        vp.width,
        vp.height,
        Some(&title),
        theme.float_border_fg,
        theme.float_bg,
    );
    if let Some(filter_row) = vp.filter_row {
        render_filter_bar(snapshot, grid, filter_row, vp.inner_left, vp.inner_w, theme);
    }
    // Draw dimmed edges first so highlighted layer/focus paths win any crossings.
    for edge in snapshot.map.edges.iter().filter(|e| e.dimmed) {
        draw_map_edge_line(edge, &snapshot.map.boxes, vp, grid, theme);
    }
    for edge in snapshot.map.edges.iter().filter(|e| !e.dimmed) {
        draw_map_edge_line(edge, &snapshot.map.boxes, vp, grid, theme);
    }
    for edge in snapshot.map.edges.iter().filter(|e| e.dimmed) {
        draw_map_edge_label(edge, &snapshot.map.boxes, vp, grid, theme);
    }
    for edge in snapshot.map.edges.iter().filter(|e| !e.dimmed) {
        draw_map_edge_label(edge, &snapshot.map.boxes, vp, grid, theme);
    }
    for node_box in &snapshot.map.boxes {
        draw_map_box(node_box, vp, grid, theme);
    }
    let footer_row = vp.top + vp.height - 2;
    let footer = build_map_footer(snapshot, theme);
    put_spans(
        grid,
        footer_row,
        vp.inner_left,
        &footer,
        vp.inner_w,
        theme.float_bg,
    );
}

fn draw_map_box(b: &FlowMapNodeBox, vp: MapViewport, grid: &mut CellGrid, theme: &UiTheme) {
    let bg = if b.selected {
        theme.dialog_selected_bg
    } else {
        theme.float_bg
    };
    let mods = if b.selected {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    };
    let border_fg = if b.selected {
        theme.plugin_accent_fg
    } else if b.dimmed {
        theme.plugin_muted_fg
    } else {
        kind_color(b.kind, theme)
    };
    let text_fg = if b.selected {
        theme.float_title_fg
    } else if b.dimmed {
        theme.plugin_muted_fg
    } else {
        theme.float_fg
    };
    let border = CellStyle {
        fg: border_fg,
        bg,
        mods,
    };
    let fill = CellStyle {
        fg: theme.float_fg,
        bg,
        mods: CellModifiers::NONE,
    };
    let text = CellStyle {
        fg: text_fg,
        bg,
        mods,
    };
    let (inner, bot, right, mid_y) = (
        b.width.saturating_sub(2),
        b.y + b.height - 1,
        b.x + b.width - 1,
        b.y + 1,
    );
    put_map_str(grid, vp, b.x, b.y, "┌", border);
    put_map_str(grid, vp, right, b.y, "┐", border);
    put_map_str(grid, vp, b.x, bot, "└", border);
    put_map_str(grid, vp, right, bot, "┘", border);
    put_map_str(grid, vp, b.x, mid_y, "│", border);
    put_map_str(grid, vp, right, mid_y, "│", border);
    for dx in 1..=inner {
        put_map_str(grid, vp, b.x + dx, b.y, "─", border);
        put_map_str(grid, vp, b.x + dx, bot, "─", border);
        put_map_str(grid, vp, b.x + dx, mid_y, " ", fill);
    }
    if let Some(group) = &b.group
        && inner > 2
    {
        let label = format!(" {} ", truncate_display(group, inner.saturating_sub(2)));
        put_map_text(grid, vp, b.x + 1, b.y, &label, border);
    }
    let truncated = truncate_display(&b.title, inner.saturating_sub(2));
    put_map_text(grid, vp, b.x + 2, mid_y, &truncated, text);
}

fn edge_cell_style(edge: &FlowMapEdgeLine, theme: &UiTheme) -> CellStyle {
    if edge.dimmed {
        CellStyle {
            fg: theme.plugin_muted_fg,
            bg: theme.float_bg,
            mods: CellModifiers::NONE,
        }
    } else if edge.highlighted {
        CellStyle {
            fg: style_color(edge.style, theme),
            bg: theme.float_bg,
            mods: CellModifiers::BOLD,
        }
    } else {
        CellStyle {
            fg: theme.plugin_muted_fg,
            bg: theme.float_bg,
            mods: CellModifiers::NONE,
        }
    }
}

fn draw_map_edge_line(
    edge: &FlowMapEdgeLine,
    boxes: &[FlowMapNodeBox],
    vp: MapViewport,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (Some(from), Some(to)) = (boxes.get(edge.from_box), boxes.get(edge.to_box)) else {
        return;
    };
    let style = edge_cell_style(edge, theme);
    if to.y >= from.y + from.height {
        let (fx, fy) = (from.x + from.width / 2, from.y + from.height);
        let (tx, ty) = (to.x + to.width / 2, to.y.saturating_sub(1));
        if fx == tx {
            for y in fy..ty {
                put_map_pipe(grid, vp, fx, y, PIPE_UP | PIPE_DOWN, style);
            }
        } else {
            draw_map_edge_bend(grid, vp, (fx, fy), (tx, ty), style);
        }
        put_map_str(grid, vp, tx, ty, "↓", style);
    } else {
        let y = from.y + 1;
        let (start, end, arrow) = if from.x + from.width <= to.x {
            (from.x + from.width, to.x, "▶")
        } else {
            (to.x + to.width, from.x, "◀")
        };
        for x in start..end.saturating_sub(1) {
            put_map_pipe(grid, vp, x, y, PIPE_LEFT | PIPE_RIGHT, style);
        }
        if end > start {
            put_map_str(grid, vp, end - 1, y, arrow, style);
        }
    }
}

const PIPE_UP: u8 = 0b0001;
const PIPE_DOWN: u8 = 0b0010;
const PIPE_LEFT: u8 = 0b0100;
const PIPE_RIGHT: u8 = 0b1000;

/// Box-drawing pipe glyphs indexed by `PIPE_UP | PIPE_DOWN | PIPE_LEFT | PIPE_RIGHT`.
const PIPE_GLYPHS: [Option<&str>; 16] = [
    None,
    None,
    None,
    Some("│"),
    None,
    Some("┘"),
    Some("┐"),
    Some("┤"),
    None,
    Some("└"),
    Some("┌"),
    Some("├"),
    Some("─"),
    Some("┴"),
    Some("┬"),
    Some("┼"),
];

/// Routes a bent edge down from `(fx, fy)`, across on `turn`, and down into
/// `(tx, ty)`, merging pipe arms with existing glyphs at shared cells.
fn draw_map_edge_bend(
    grid: &mut CellGrid,
    vp: MapViewport,
    (fx, fy): (usize, usize),
    (tx, ty): (usize, usize),
    style: CellStyle,
) {
    let turn = ty.saturating_sub(1).max(fy);
    for y in fy..turn {
        put_map_pipe(grid, vp, fx, y, PIPE_UP | PIPE_DOWN, style);
    }
    let (lo, hi) = if fx < tx { (fx, tx) } else { (tx, fx) };
    for x in (lo + 1)..hi {
        put_map_pipe(grid, vp, x, turn, PIPE_LEFT | PIPE_RIGHT, style);
    }
    let (leave, enter) = if fx < tx {
        (PIPE_UP | PIPE_RIGHT, PIPE_DOWN | PIPE_LEFT)
    } else {
        (PIPE_UP | PIPE_LEFT, PIPE_DOWN | PIPE_RIGHT)
    };
    put_map_pipe(grid, vp, fx, turn, leave, style);
    put_map_pipe(grid, vp, tx, turn, enter, style);
}

/// Merges `arms` with any existing pipe glyph at `(cx, cy)` so corners, tees
/// (`├`, `┤`, `┬`, `┴`) and crossings (`┼`) stay connected in any draw order.
fn put_map_pipe(
    grid: &mut CellGrid,
    vp: MapViewport,
    cx: usize,
    cy: usize,
    arms: u8,
    style: CellStyle,
) {
    let Some((row, col)) = map_cell_pos(vp, cx, cy) else {
        return;
    };
    let existing = grid
        .get(row, col)
        .map_or(0, |cell| pipe_arms(grid.resolve_grapheme(&cell.grapheme)));
    let mask = usize::from(existing | arms);
    if let Some(glyph) = PIPE_GLYPHS.get(mask).copied().flatten() {
        grid.set_cell(row, col, glyph, style.fg, style.bg, None, style.mods);
    }
}

fn pipe_arms(glyph: &str) -> u8 {
    PIPE_GLYPHS
        .iter()
        .position(|&g| g == Some(glyph))
        .and_then(|idx| u8::try_from(idx).ok())
        .unwrap_or(0)
}

fn draw_map_edge_label(
    edge: &FlowMapEdgeLine,
    boxes: &[FlowMapNodeBox],
    vp: MapViewport,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(label) = &edge.label else {
        return;
    };
    let (Some(from), Some(to)) = (boxes.get(edge.from_box), boxes.get(edge.to_box)) else {
        return;
    };
    let style = edge_cell_style(edge, theme);
    if to.y >= from.y + from.height {
        put_map_text(
            grid,
            vp,
            to.x + to.width / 2 + 2,
            to.y.saturating_sub(1),
            label,
            style,
        );
    } else {
        let start = if from.x + from.width <= to.x {
            from.x + from.width
        } else {
            to.x + to.width
        };
        put_map_text(grid, vp, start, from.y, label, style);
    }
}

fn put_map_str(
    grid: &mut CellGrid,
    vp: MapViewport,
    cx: usize,
    cy: usize,
    glyph: &str,
    style: CellStyle,
) {
    if let Some((row, col)) = map_cell_pos(vp, cx, cy) {
        grid.set_cell(row, col, glyph, style.fg, style.bg, None, style.mods);
    }
}

/// The screen `(row, col)` of map cell `(cx, cy)`, or `None` when it is
/// scrolled out of the viewport.
fn map_cell_pos(vp: MapViewport, cx: usize, cy: usize) -> Option<(u16, u16)> {
    if cx < vp.scroll_x || cy < vp.scroll_y {
        return None;
    }
    let (rx, ry) = (cx - vp.scroll_x, cy - vp.scroll_y);
    if rx >= vp.inner_w || ry >= vp.inner_h {
        return None;
    }
    let col = vp.inner_left + u16::try_from(rx).unwrap_or(0);
    let row = vp.inner_top + u16::try_from(ry).unwrap_or(0);
    Some((row, col))
}

fn put_map_text(
    grid: &mut CellGrid,
    vp: MapViewport,
    cx: usize,
    cy: usize,
    text: &str,
    style: CellStyle,
) {
    let mut off = 0usize;
    for g in sanitize_text(text).graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw > 0 {
            put_map_str(grid, vp, cx + off, cy, g, style);
            off += gw;
        }
    }
}
