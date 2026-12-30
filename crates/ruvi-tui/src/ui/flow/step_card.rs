//! The step card: one node of a flow, in the box every window uses
//! (decision 0099), over the code. The code keeps its colors, since the card
//! takes the keyboard only while the user writes in it.

use ruvi_core::flow::{FlowInputState, FlowNodeKind, FlowSnapshot};
use ruvi_core::layout::Rect;

use super::{MIN_OVERLAY_COLS, MIN_OVERLAY_ROWS, RESERVED_BOTTOM_ROWS, kind_color, plain, styled};
use crate::ui::PluginRole;
use crate::ui::block::{Block, KeyHint, RIGHT_PAD, TEXT_AT, draw_block, tint_bar};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{Span, put_spans, width};
use crate::ui::render::UiTheme;
use crate::ui::responsive::wrap_text;
use crate::ui::sanitize::sanitize_text;

const MAX_WIDTH: u16 = 68;
const MIN_WIDTH: u16 = 28;
const RIGHT_MARGIN: u16 = 1;
const MAX_BODY_LINES: usize = 6;
const MAX_BRANCH_LINES: usize = 4;
/// Rows the field takes: an empty one and the field.
const FIELD_ROWS: usize = 2;
/// Blank columns on each side of the text in the field.
const FIELD_PAD: u16 = 1;
/// Between where the step is in the flow and which plugin shows it.
const BESIDE_SEPARATOR: &str = "   ";
/// Shown in an empty field whose plugin says nothing.
const PLACEHOLDER: &str = "Type a reply";
/// The keys Ruvi gives every step card.
const STEP_KEYS: [KeyHint; 3] = [("m", "map"), ("n/p", "step"), ("q", "close")];
/// The keys while the user writes.
pub(super) const WRITING_KEYS: [KeyHint; 2] = [("Enter", "send"), ("Esc", "cancel")];

const fn kind_word(kind: FlowNodeKind) -> &'static str {
    match kind {
        FlowNodeKind::Explain => "Explain",
        FlowNodeKind::Risk => "Risk",
        FlowNodeKind::Question => "Question",
        FlowNodeKind::Tip => "Tip",
    }
}

/// Renders the step card of an active [`FlowSnapshot`] onto `grid`. The
/// map has a tab of its own ([`super::render_map_tab`]).
pub fn render_flow(snapshot: &FlowSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    let usable = grid.height().saturating_sub(RESERVED_BOTTOM_ROWS);
    let max_w = grid.width().saturating_sub(RIGHT_MARGIN * 2);
    if max_w < MIN_OVERLAY_COLS || usable < MIN_OVERLAY_ROWS {
        return;
    }
    let width = max_w.min(MAX_WIDTH).max(MIN_WIDTH.min(max_w));
    let text_w = usize::from(width.saturating_sub(TEXT_AT + RIGHT_PAD)).max(1);
    let lines = step_lines(snapshot, text_w, theme);
    let field = snapshot.input.as_ref();
    let rows = lines.len() + field.map_or(0, |_| FIELD_ROWS);

    let title = sanitize_text(&snapshot.title);
    let beside = beside(snapshot);
    let actions = action_keys(snapshot);
    let keys = keys(snapshot, &actions);
    let mut block = Block {
        role: None,
        title: &title,
        beside: &beside,
        keys: &keys,
        airy: true,
    };
    // The empty rows go first when the card is taller than the screen.
    block.airy = block.size(text_w, rows).1 <= usable;
    let height = block.size(text_w, rows).1.min(usable);
    let area = Rect {
        row: usable - height,
        col: grid.width().saturating_sub(RIGHT_MARGIN + width),
        width,
        height,
    };
    let mut content = draw_block(grid, area, &block, theme);
    tint_bar(
        grid,
        area,
        kind_color(snapshot.active_node.kind, theme),
        theme,
    );
    if let Some(input) = field.filter(|_| content.height > 0) {
        let at = Rect {
            row: content.row + content.height - 1,
            height: 1,
            ..content
        };
        draw_field(input, at, grid, theme);
        let taken = u16::try_from(FIELD_ROWS).unwrap_or(u16::MAX);
        content.height = content.height.saturating_sub(taken);
    }
    for (row, spans) in (content.row..content.row + content.height).zip(&lines) {
        put_spans(grid, row, content.col, spans, text_w, theme.block_bg());
    }
}

/// Which step this is, and the plugin that shows it: a card never hides who
/// speaks.
fn beside(snapshot: &FlowSnapshot) -> String {
    let step = format!("{}/{}", snapshot.active_index + 1, snapshot.total_nodes);
    let plugin = snapshot.asker();
    [&step, BESIDE_SEPARATOR, &sanitize_text(&plugin)].concat()
}

/// The actions of the step that have a key.
fn action_keys(snapshot: &FlowSnapshot) -> Vec<(String, String)> {
    let actions = snapshot.active_node.actions.iter();
    actions
        .filter_map(|a| Some((a.key?.to_string(), sanitize_text(&a.label).into_owned())))
        .collect()
}

fn keys<'a>(snapshot: &FlowSnapshot, actions: &'a [(String, String)]) -> Vec<KeyHint<'a>> {
    if snapshot.input.is_some() {
        return WRITING_KEYS.to_vec();
    }
    let actions = actions.iter().map(|(key, does)| (&**key, &**does));
    actions.chain(STEP_KEYS).collect()
}

/// What the step says: its kind and name, its text and its branches.
fn step_lines(snapshot: &FlowSnapshot, text_w: usize, theme: &UiTheme) -> Vec<Vec<Span>> {
    let node = &snapshot.active_node;
    let kind = kind_color(node.kind, theme);
    let mut lines = vec![vec![
        styled(kind_word(node.kind), kind, CellModifiers::BOLD),
        plain("  ", theme.float_fg),
        styled(&node.title, theme.float_fg, CellModifiers::BOLD),
    ]];
    let body = sanitize_lines(&node.body, text_w);
    let body = body.into_iter().take(MAX_BODY_LINES);
    lines.extend(body.map(|line| vec![plain(line, theme.float_fg)]));
    for (i, branch) in snapshot.branches.iter().take(MAX_BRANCH_LINES).enumerate() {
        let key = theme.plugin_fg(PluginRole::Key);
        lines.push(vec![
            styled(format!("{}  ", i + 1), key, CellModifiers::BOLD),
            plain(&branch.label, theme.float_fg),
        ]);
    }
    lines
}

fn sanitize_lines(text: &str, text_w: usize) -> Vec<String> {
    let wrapped = text
        .lines()
        .map(|line| wrap_text(&sanitize_text(line), text_w));
    wrapped.flatten().collect()
}

/// Draws the row where the user writes, on its darker panel, scrolled so
/// that the cursor shows.
fn draw_field(input: &FlowInputState, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    let (fg, bg) = (theme.float_fg, theme.float_bg);
    for col in area.col..area.col.saturating_add(area.width) {
        grid.set_cell(area.row, col, " ", fg, bg, None, CellModifiers::NONE);
    }
    let room = usize::from(area.width.saturating_sub(2 * FIELD_PAD));
    let empty = input.buffer.is_empty();
    let (text, color) = match (empty, input.placeholder.is_empty()) {
        (false, _) => (input.buffer.as_str(), fg),
        (true, false) => (
            input.placeholder.as_str(),
            theme.plugin_fg(PluginRole::Muted),
        ),
        (true, true) => (PLACEHOLDER, theme.plugin_fg(PluginRole::Muted)),
    };
    let cursor = if empty { 0 } else { input.cursor };
    let at = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(i, _)| i);
    let (mut before, rest) = text.split_at(at);
    let mut rest = rest.chars();
    let under = rest.next().map_or_else(|| " ".to_owned(), String::from);
    while width(before) + width(&under) > room {
        let mut cut = before.chars();
        if cut.next().is_none() {
            break;
        }
        before = cut.as_str();
    }
    let spans = [
        plain(before, color),
        styled(under, color, CellModifiers::REVERSE),
        plain(rest.as_str(), color),
    ];
    put_spans(grid, area.row, area.col + FIELD_PAD, &spans, room, bg);
}
