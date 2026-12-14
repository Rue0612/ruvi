//! Layer filter bar, theme style mapping, legend, and hit-testing helpers
//! for `ui/flow` `Map` mode (ADR 0018, AGENTS.md rules 4 and 10).

use ruvi_core::flow::{FlowSnapshot, FlowStyle};
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::{Span, plain, put_spans, styled};

/// Label of the implicit "show everything" pill in the map filter bar.
pub(super) const ALL_FILTER_LABEL: &str = "All";
/// Display gap (in cells) between adjacent filter pills.
const PILL_GAP: usize = 1;
/// Prefix/suffix width of a rendered pill (`[label]` = 2 brackets).
const PILL_FRAME_WIDTH: usize = 2;

/// Target hit by a mouse click inside `ui/flow` `Map` mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowMapHit<'a> {
    /// Clicked a node box in the flowchart canvas.
    Node(&'a str),
    /// Clicked a layer filter pill (`None` = `All`, `Some(id)` = filter id).
    Filter(Option<&'a str>),
}

/// Positioned filter pill in map-bar coordinates (0-based offset from `inner_left`).
pub(super) struct FilterPill<'a> {
    pub id: Option<&'a str>,
    pub label: &'a str,
    pub style: FlowStyle,
    pub selected: bool,
    pub start: usize,
    pub end: usize,
}

/// Maps a semantic [`FlowStyle`] strictly to an existing [`UiTheme`] color key.
#[must_use]
pub(super) const fn style_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default => theme.plugin_accent_fg,
        FlowStyle::Accent => theme.plugin_accent_fg,
        FlowStyle::Ok => theme.plugin_ok_fg,
        FlowStyle::Info => theme.plugin_info_fg,
        FlowStyle::Warn => theme.plugin_warn_fg,
        FlowStyle::Risk => theme.plugin_error_fg,
    }
}

/// Builds the ordered pill layout (`All`, then each configured filter) within `max_width`.
pub(super) fn build_filter_pills(snapshot: &FlowSnapshot, max_width: usize) -> Vec<FilterPill<'_>> {
    if snapshot.filters.is_empty() || max_width == 0 {
        return Vec::new();
    }
    let mut pills = Vec::with_capacity(snapshot.filters.len() + 1);
    let mut col = 0usize;

    let all_w = UnicodeWidthStr::width(ALL_FILTER_LABEL) + PILL_FRAME_WIDTH;
    if all_w <= max_width {
        pills.push(FilterPill {
            id: None,
            label: ALL_FILTER_LABEL,
            style: FlowStyle::Accent,
            selected: snapshot.active_filter.is_none(),
            start: col,
            end: col + all_w,
        });
        col += all_w + PILL_GAP;
    }

    for filter in &snapshot.filters {
        let w = UnicodeWidthStr::width(filter.label.as_str()) + PILL_FRAME_WIDTH;
        if col + w > max_width {
            break;
        }
        pills.push(FilterPill {
            id: Some(filter.id.as_str()),
            label: filter.label.as_str(),
            style: filter.style,
            selected: snapshot.active_filter.as_deref() == Some(filter.id.as_str()),
            start: col,
            end: col + w,
        });
        col += w + PILL_GAP;
    }
    pills
}

/// Renders the interactive layer filter pill bar onto `row` starting at `col`.
pub(super) fn render_filter_bar(
    snapshot: &FlowSnapshot,
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    max_width: usize,
    theme: &UiTheme,
) {
    for pill in build_filter_pills(snapshot, max_width) {
        let text = format!("[{}]", pill.label);
        let (fg, bg, mods) = if pill.selected {
            (
                style_color(pill.style, theme),
                theme.dialog_selected_bg,
                CellModifiers::BOLD,
            )
        } else {
            (theme.plugin_muted_fg, theme.float_bg, CellModifiers::NONE)
        };
        let x = col.saturating_add(u16::try_from(pill.start).unwrap_or(0));
        let span = [styled(text, fg, mods)];
        put_spans(grid, row, x, &span, pill.end - pill.start, bg);
    }
}

/// Hit-tests `rel_x` (offset from `inner_left`) on the filter bar row.
pub(super) fn hit_test_filter_bar(
    snapshot: &FlowSnapshot,
    rel_x: usize,
    max_width: usize,
) -> Option<FlowMapHit<'_>> {
    build_filter_pills(snapshot, max_width)
        .into_iter()
        .find(|p| rel_x >= p.start && rel_x < p.end)
        .map(|p| FlowMapHit::Filter(p.id))
}

/// Minimum inner width needed to show all filter pills on one row.
pub(super) fn filter_bar_width(snapshot: &FlowSnapshot) -> usize {
    if snapshot.filters.is_empty() {
        return 0;
    }
    let all_w = UnicodeWidthStr::width(ALL_FILTER_LABEL) + PILL_FRAME_WIDTH;
    snapshot.filters.iter().fold(all_w, |acc, f| {
        acc + PILL_GAP + UnicodeWidthStr::width(f.label.as_str()) + PILL_FRAME_WIDTH
    })
}

/// Minimum inner width needed to show the map footer and legend without truncation.
pub(super) fn map_footer_width(snapshot: &FlowSnapshot) -> usize {
    let base = "[m] Step  [n/p] Move  [Click] Jump  [q] Close".len();
    if snapshot.filters.is_empty() {
        return base;
    }
    let layer_hint = "[Tab] Layer  ".len();
    let sep = "  │ ".len();
    let legend: usize = snapshot
        .filters
        .iter()
        .map(|f| UnicodeWidthStr::width(f.label.as_str()) + 3)
        .sum();
    base + layer_hint + sep + legend
}

/// Builds footer key hints plus a compact theme-colored legend when layer
/// filters are present.
pub(super) fn build_map_footer(snapshot: &FlowSnapshot, theme: &UiTheme) -> Vec<Span> {
    let mut spans: Vec<Span> = [
        ("[m]", " Step  "),
        ("[n/p]", " Move  "),
        ("[Click]", " Jump  "),
    ]
    .into_iter()
    .flat_map(|(k, d)| {
        [
            styled(k, theme.plugin_key_fg, CellModifiers::BOLD),
            plain(d, theme.plugin_muted_fg),
        ]
    })
    .collect();
    if !snapshot.filters.is_empty() {
        spans.push(styled("[Tab]", theme.plugin_key_fg, CellModifiers::BOLD));
        spans.push(plain(" Layer  ", theme.plugin_muted_fg));
    }
    spans.push(styled("[q]", theme.plugin_key_fg, CellModifiers::BOLD));
    spans.push(plain(" Close", theme.plugin_muted_fg));

    if !snapshot.filters.is_empty() {
        spans.push(plain("  │ ", theme.plugin_muted_fg));
        for filter in &snapshot.filters {
            spans.push(styled(
                "━ ",
                style_color(filter.style, theme),
                CellModifiers::BOLD,
            ));
            spans.push(plain(format!("{} ", filter.label), theme.plugin_muted_fg));
        }
    }
    spans
}
