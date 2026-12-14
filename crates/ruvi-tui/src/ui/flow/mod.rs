//! Theme-only TUI renderer for [`ruvi_core::flow::FlowSnapshot`] (AGENTS.md rule 4).
//!
//! Renders both `Step` mode (compact floating card with kind badge, wrapped body,
//! branches, action bar, and inline reply prompt) and `Map` mode (bird's-eye
//! box-drawing flowchart with mouse hit-testing) using exclusively [`UiTheme`] keys.

mod layers;
mod map;

use ruvi_core::flow::{FlowNodeKind, FlowSnapshot, FlowViewMode};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, draw_rounded_box};
use crate::ui::sanitize::sanitize_text;

pub use self::layers::FlowMapHit;
pub use self::map::{hit_test_flow_map, hit_test_flow_map_target};

pub(super) const RESERVED_BOTTOM_ROWS: u16 = 2;
pub(super) const MIN_OVERLAY_COLS: u16 = 20;
pub(super) const MIN_OVERLAY_ROWS: u16 = 6;
pub(super) const BORDER: u16 = 2;
pub(super) const PADDING: u16 = 1;
const STEP_MAX_WIDTH: u16 = 68;
const STEP_MIN_WIDTH: u16 = 28;
const STEP_RIGHT_MARGIN: u16 = 1;
const MAX_BODY_LINES: usize = 6;
const MAX_BRANCH_LINES: usize = 4;
const ELLIPSIS: &str = "…";

pub(super) type Span = (String, Color, CellModifiers);

pub(super) const fn kind_color(kind: FlowNodeKind, theme: &UiTheme) -> Color {
    match kind {
        FlowNodeKind::Explain => theme.plugin_info_fg,
        FlowNodeKind::Risk => theme.plugin_error_fg,
        FlowNodeKind::Question => theme.plugin_warn_fg,
        FlowNodeKind::Tip => theme.plugin_ok_fg,
    }
}

const fn kind_badge(kind: FlowNodeKind) -> &'static str {
    match kind {
        FlowNodeKind::Explain => "[explain]",
        FlowNodeKind::Risk => "[risk]",
        FlowNodeKind::Question => "[question]",
        FlowNodeKind::Tip => "[tip]",
    }
}

pub(super) fn styled(text: impl Into<String>, fg: Color, mods: CellModifiers) -> Span {
    (text.into(), fg, mods)
}

pub(super) fn plain(text: impl Into<String>, fg: Color) -> Span {
    (text.into(), fg, CellModifiers::NONE)
}

/// Renders an active [`FlowSnapshot`] (`Step` card or `Map` flowchart) onto `grid`.
pub fn render_flow(snapshot: &FlowSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    match snapshot.mode {
        FlowViewMode::Step => render_step_card(snapshot, grid, theme),
        FlowViewMode::Map => map::render_map_overlay(snapshot, grid, theme),
    }
}

fn render_step_card(snapshot: &FlowSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    let usable = grid.height().saturating_sub(RESERVED_BOTTOM_ROWS);
    let max_w = grid.width().saturating_sub(STEP_RIGHT_MARGIN * 2);
    if max_w < MIN_OVERLAY_COLS || usable < MIN_OVERLAY_ROWS {
        return;
    }
    let width = max_w.min(STEP_MAX_WIDTH).max(STEP_MIN_WIDTH.min(max_w));
    let text_w = usize::from(width.saturating_sub(BORDER + PADDING * 2)).max(1);
    let lines = build_step_lines(snapshot, text_w, theme);
    let max_inner = usize::from(usable.saturating_sub(BORDER));
    let shown = &lines[..lines.len().min(max_inner)];
    let height = u16::try_from(shown.len()).unwrap_or(usable) + BORDER;
    let top = usable.saturating_sub(height);
    let left = grid.width().saturating_sub(STEP_RIGHT_MARGIN + width);
    let title = snapshot.display_title();
    draw_rounded_box(
        grid,
        top,
        left,
        width,
        height,
        Some(&title),
        theme.float_border_fg,
        theme.float_bg,
    );
    for (i, spans) in shown.iter().enumerate() {
        let row = top + 1 + u16::try_from(i).unwrap_or(0);
        put_spans(grid, row, left + 1 + PADDING, spans, text_w, theme.float_bg);
    }
}

fn build_step_lines(snapshot: &FlowSnapshot, text_w: usize, theme: &UiTheme) -> Vec<Vec<Span>> {
    let node = &snapshot.active_node;
    let mut lines: Vec<Vec<Span>> = vec![vec![
        styled(
            kind_badge(node.kind),
            kind_color(node.kind, theme),
            CellModifiers::BOLD,
        ),
        plain(" ", theme.float_fg),
        styled(&node.title, theme.float_title_fg, CellModifiers::BOLD),
        plain(
            format!(" ({}/{})", snapshot.active_index + 1, snapshot.total_nodes),
            theme.plugin_muted_fg,
        ),
    ]];
    for para in node.body.lines() {
        for wrapped in wrap_text(para, text_w) {
            if lines.len() > MAX_BODY_LINES {
                break;
            }
            lines.push(vec![plain(wrapped, theme.float_fg)]);
        }
    }
    for (i, branch) in snapshot.branches.iter().take(MAX_BRANCH_LINES).enumerate() {
        lines.push(vec![
            styled(
                format!("{}: ", i + 1),
                theme.plugin_key_fg,
                CellModifiers::BOLD,
            ),
            plain(&branch.label, theme.plugin_accent_fg),
        ]);
    }
    if let Some(input) = &snapshot.input {
        let mut prompt = vec![styled("> ", theme.plugin_accent_fg, CellModifiers::BOLD)];
        if input.buffer.is_empty() {
            let ph = if input.placeholder.is_empty() {
                "Type reply..."
            } else {
                &input.placeholder
            };
            prompt.push(styled(ph, theme.plugin_muted_fg, CellModifiers::ITALIC));
        } else {
            prompt.push(plain(&input.buffer, theme.float_fg));
        }
        prompt.push(styled("█", theme.plugin_accent_fg, CellModifiers::REVERSE));
        prompt.push(plain("  Enter send · Esc cancel", theme.plugin_muted_fg));
        lines.push(prompt);
    }
    lines.push(build_action_bar(snapshot, theme));
    lines
}

fn build_action_bar(snapshot: &FlowSnapshot, theme: &UiTheme) -> Vec<Span> {
    let mut bar = Vec::new();
    for action in &snapshot.active_node.actions {
        if let Some(key) = action.key {
            bar.push(styled(
                format!("[{key}]"),
                theme.plugin_key_fg,
                CellModifiers::BOLD,
            ));
            bar.push(plain(format!(" {}  ", action.label), theme.plugin_muted_fg));
        } else {
            bar.push(plain(format!("{}  ", action.label), theme.plugin_accent_fg));
        }
    }
    for (key, desc) in [("[m]", " Map  "), ("[n/p]", " Step  "), ("[q]", " Close")] {
        bar.push(styled(key, theme.plugin_key_fg, CellModifiers::BOLD));
        bar.push(plain(desc, theme.plugin_muted_fg));
    }
    bar
}

pub(super) fn put_spans(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    spans: &[Span],
    max: usize,
    bg: Color,
) {
    let total: usize = spans
        .iter()
        .map(|(t, ..)| UnicodeWidthStr::width(t.as_str()))
        .sum();
    let limit = if total > max {
        max.saturating_sub(UnicodeWidthStr::width(ELLIPSIS))
    } else {
        max
    };
    let (mut used, mut last_fg) = (0usize, None);
    'outer: for (text, fg, mods) in spans {
        for g in sanitize_text(text).graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if used + gw > limit {
                break 'outer;
            }
            let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
            grid.set_cell(row, c, g, *fg, bg, None, *mods);
            if gw == 2 {
                grid.set_continuation(row, c + 1, *fg, bg, None, *mods);
            }
            used += gw;
            last_fg = Some(*fg);
        }
    }
    if total > max
        && let Some(fg) = last_fg
    {
        let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
        grid.set_cell(row, c, ELLIPSIS, fg, bg, None, CellModifiers::NONE);
    }
}

fn wrap_text(text: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let sep = usize::from(!line.is_empty());
        if !line.is_empty()
            && UnicodeWidthStr::width(line.as_str()) + sep + UnicodeWidthStr::width(word) > max
        {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            if !line.is_empty()
                && UnicodeWidthStr::width(line.as_str()) + UnicodeWidthStr::width(g) > max
            {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(g);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

pub(super) fn truncate_display(text: &str, max: usize) -> String {
    if UnicodeWidthStr::width(text) <= max {
        return text.to_owned();
    }
    let limit = max.saturating_sub(UnicodeWidthStr::width(ELLIPSIS));
    let (mut out, mut used) = (String::new(), 0usize);
    for g in sanitize_text(text).graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if used + gw > limit {
            break;
        }
        out.push_str(g);
        used += gw;
    }
    if max > 0 {
        out.push_str(ELLIPSIS);
    }
    out
}

#[cfg(test)]
#[path = "../flow_tests.rs"]
mod tests;
