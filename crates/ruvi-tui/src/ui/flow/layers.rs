//! Layer filter bar, theme style mapping, legend, and hit-testing helpers
//! for `ui/flow` `Map` mode (ADR 0018, AGENTS.md rules 4 and 10).

use crate::ui::PluginRole;
use ruvi_core::flow::{FlowSnapshot, FlowStyle};
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::overlays::put_spans;
use crate::ui::render::UiTheme;
use crate::ui::selection::{SELECTION_GLYPH, SELECTION_MARKER_WIDTH};

use super::styled;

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
    pub selected: bool,
    pub start: usize,
    pub end: usize,
}

/// Maps a semantic [`FlowStyle`] strictly to an existing [`UiTheme`] color key.
#[must_use]
pub(super) const fn style_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default => theme.plugin_fg(PluginRole::Accent),
        FlowStyle::Accent => theme.plugin_fg(PluginRole::Accent),
        FlowStyle::Ok => theme.plugin_fg(PluginRole::Ok),
        FlowStyle::Info => theme.plugin_fg(PluginRole::Info),
        FlowStyle::Warn => theme.plugin_fg(PluginRole::Warn),
        FlowStyle::Risk => theme.plugin_fg(PluginRole::Error),
        FlowStyle::Muted => theme.plugin_fg(PluginRole::Muted),
    }
}

/// Builds the ordered pill layout (`All`, then each configured filter) within `max_width`.
pub(super) fn build_filter_pills(snapshot: &FlowSnapshot, max_width: usize) -> Vec<FilterPill<'_>> {
    if snapshot.filters.is_empty() || max_width == 0 {
        return Vec::new();
    }
    let mut pills = Vec::with_capacity(snapshot.filters.len() + 1);
    let mut col = 0usize;

    let all_selected = snapshot.active_filter.is_none();
    let all_w = pill_width(ALL_FILTER_LABEL, all_selected);
    if all_w <= max_width {
        pills.push(FilterPill {
            id: None,
            label: ALL_FILTER_LABEL,
            selected: all_selected,
            start: col,
            end: col + all_w,
        });
        col += all_w + PILL_GAP;
    }

    for filter in &snapshot.filters {
        let selected = snapshot.active_filter.as_deref() == Some(filter.id.as_str());
        let w = pill_width(&filter.label, selected);
        if col + w > max_width {
            break;
        }
        pills.push(FilterPill {
            id: Some(filter.id.as_str()),
            label: filter.label.as_str(),
            selected,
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
        let x = col.saturating_add(u16::try_from(pill.start).unwrap_or(0));
        render_pill(grid, (row, x), pill.label, pill.selected, theme);
    }
}

/// Columns that a pill takes.
pub(in crate::ui) fn pill_width(label: &str, is_selected: bool) -> usize {
    let marker = if is_selected {
        SELECTION_MARKER_WIDTH
    } else {
        0
    };
    UnicodeWidthStr::width(label) + PILL_FRAME_WIDTH + marker
}

/// Draws one pill, whole, from `(row, col)`.
pub(in crate::ui) fn render_pill(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    label: &str,
    is_selected: bool,
    theme: &UiTheme,
) {
    let width = pill_width(label, is_selected);
    if is_selected {
        let mods = CellModifiers::BOLD | CellModifiers::MARKED;
        let spans = [
            styled("[", theme.fg, mods),
            styled(SELECTION_GLYPH, theme.dialog_key_fg, mods),
            styled(format!(" {label}]"), theme.fg, mods),
        ];
        put_spans(grid, row, col, &spans, width, theme.dialog_selected_bg);
    } else {
        let muted = theme.plugin_fg(PluginRole::Muted);
        let span = [styled(format!("[{label}]"), muted, CellModifiers::NONE)];
        put_spans(grid, row, col, &span, width, theme.float_bg);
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
