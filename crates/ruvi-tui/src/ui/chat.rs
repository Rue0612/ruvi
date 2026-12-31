//! Draws the harness chat (decision 0032) from its layout: panels with a
//! bar on the left, plain blocks indented, the selected block on its own
//! background. Every color comes from the theme; plugin text is drawn as
//! plain text.

use ruvi_core::chat::layout_cols::{CARE_COLS, LEAD_COLS, text_col, title_end};
use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::chat::{
    ChatBlock, ChatBlockKind, ChatLayout, ChatMatch, ChatRowKind, ChatSubject, ChatTask, ChatView,
};
use ruvi_core::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::block::CARE_MARK;
use crate::ui::block_row::{BlockRow, put_gap};
use crate::ui::chat_card::{ChatCard, ChatCardState, render_card_row};
use crate::ui::chat_task::{ChatTaskKeys, DOT, TaskRow, render_task_row};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::put_spans;
use crate::ui::render::match_colors::MatchColors;
use crate::ui::shown_text::{cells, shown_cells};
use crate::ui::{Color, PluginRole, UiTheme};

/// The bar on the left of a panel.
const PANEL_BAR: &str = "▎";
/// The bar on the left of a message marked to reply to.
const MARK_BAR: &str = "█";
/// The mark before a tool the agent ran.
const TOOL_MARK: &str = "∵";
/// The mark before the end of a turn.
const TURN_MARK: &str = "■";
/// The mark before a warning block.
const WARN_MARK: &str = "!";

/// The role that colors a block's bar, mark or first line.
const fn accent_role(kind: ChatBlockKind) -> PluginRole {
    match kind {
        ChatBlockKind::User | ChatBlockKind::Image => PluginRole::Info,
        ChatBlockKind::Review | ChatBlockKind::TurnMeta => PluginRole::Accent,
        ChatBlockKind::ReviewEnded | ChatBlockKind::Tool => PluginRole::Key,
        ChatBlockKind::Question | ChatBlockKind::Permission | ChatBlockKind::Warning => {
            PluginRole::Warn
        }
        // A task takes its color from its state.
        ChatBlockKind::Agent
        | ChatBlockKind::Notice
        | ChatBlockKind::Task
        | ChatBlockKind::Subtask => PluginRole::Muted,
    }
}

/// The color of the bar of a panel of `kind`: an ordinary question has the
/// gray of an ordinary box (decision 0099).
fn panel_bar(kind: ChatBlockKind, theme: &UiTheme) -> Color {
    match kind {
        ChatBlockKind::Question => theme.gutter_fg,
        _ => theme.plugin_fg(accent_role(kind)),
    }
}

/// The color and modifiers of a text row of a block of `kind`.
fn text_style(kind: ChatBlockKind, first: bool, theme: &UiTheme) -> (Color, CellModifiers) {
    match kind {
        ChatBlockKind::Question if first => (theme.fg, CellModifiers::BOLD),
        ChatBlockKind::Review | ChatBlockKind::ReviewEnded | ChatBlockKind::Permission if first => {
            (theme.plugin_fg(accent_role(kind)), CellModifiers::BOLD)
        }
        ChatBlockKind::Warning => (theme.plugin_fg(PluginRole::Warn), CellModifiers::NONE),
        ChatBlockKind::TurnMeta | ChatBlockKind::Notice => {
            (theme.plugin_fg(PluginRole::Muted), CellModifiers::NONE)
        }
        _ => (theme.fg, CellModifiers::NONE),
    }
}

/// What one frame of a chat draws.
#[derive(Clone, Copy, Debug)]
pub struct ChatFrame<'a> {
    /// The chat's blocks.
    pub blocks: &'a [ChatBlock],
    /// Their rows at the chat's width.
    pub layout: &'a ChatLayout,
    /// Cursor and scroll.
    pub view: &'a ChatView,
    /// Search matches by block, drawn as in a file (`Search`, `CurSearch`).
    pub matches: &'a BTreeMap<usize, Vec<ChatMatch>>,
    /// Indices of the blocks marked to reply to.
    pub marked: &'a BTreeSet<usize>,
    /// The line of each task, by block.
    pub tasks: &'a BTreeMap<usize, &'a ChatTask>,
    /// The keys under the line of a selected task.
    pub task_keys: &'a ChatTaskKeys,
    /// The questions that wait for an answer, by block.
    pub cards: &'a BTreeMap<usize, ChatCard<'a>>,
}

/// Draws the rows of `frame.layout` from `frame.view.top` into `area`.
pub fn render_chat(grid: &mut CellGrid, area: Rect, frame: &ChatFrame<'_>, theme: &UiTheme) {
    let ChatFrame {
        blocks,
        layout,
        view,
        ..
    } = *frame;
    let selected = view.selected(layout);
    for screen_row in 0..area.height {
        let row = area.row + screen_row;
        let Some(line) = layout.rows.get(view.top + usize::from(screen_row)) else {
            fill(grid, row, area, theme.bg);
            continue;
        };
        let block = &blocks[line.block];
        let is_selected = selected == Some(line.block);
        let task = task_row(frame, line.block, is_selected);
        // The keys of a task are under it, not on it.
        if line.kind == ChatRowKind::Gap || (task.is_some() && line.kind == ChatRowKind::Hint) {
            fill(grid, row, area, theme.bg);
            if let Some(task) = task {
                let look = BlockRow::plain(theme.bg);
                render_task_row(grid, (row, area), line.kind, &task, look, theme);
            }
            continue;
        }
        let card = frame.cards.get(&line.block);
        let look = message_look(block.kind, is_selected, card, theme);
        fill(grid, row, area, look.bg);
        put_bar(
            grid,
            (row, area),
            (block.kind, look),
            frame.marked.contains(&line.block),
            theme,
        );
        if let Some(task) = task {
            render_task_row(grid, (row, area), line.kind, &task, look, theme);
            continue;
        }
        if let Some(card) = card {
            let care = block.kind == ChatBlockKind::Permission;
            let look = (look, care.then(|| panel_bar(block.kind, theme)));
            render_card_row(grid, (row, area), line.kind, card, look, theme);
        }
        if let (ChatRowKind::Subject, Some(subject)) = (line.kind, &block.subject) {
            put_subject(grid, (row, area), subject, look, theme);
        }
        if let ChatRowKind::Text { first, start, end } = line.kind {
            put_row(
                grid,
                (row, area),
                frame,
                (line.block, first, start..end),
                look,
                theme,
            );
        }
    }
}

/// Screen `(row, col)` for the terminal hardware cursor in `area`: the active
/// choice row during [`ChatCardState::Choosing`], or the first visible row of
/// the selected block otherwise.
#[must_use]
pub fn chat_cursor(area: Rect, frame: &ChatFrame<'_>) -> Option<(u16, u16)> {
    if area.width == 0 || area.height == 0 {
        return None;
    }
    let selected = frame.view.selected(frame.layout)?;
    let visible_end = frame
        .view
        .top
        .saturating_add(usize::from(area.height))
        .min(frame.layout.rows.len());
    let mut visible = frame.view.top..visible_end;
    let choice_row = match frame.cards.get(&selected).map(|c| c.state) {
        Some(ChatCardState::Choosing(choice)) => visible
            .clone()
            .find(|&r| {
                let row = frame.layout.rows[r];
                row.block == selected
                    && matches!(
                        row.kind,
                        ChatRowKind::Answer {
                            index,
                            first: true,
                            ..
                        } if index == choice
                    )
            })
            .or_else(|| {
                visible.clone().find(|&r| {
                    let row = frame.layout.rows[r];
                    row.block == selected
                        && matches!(row.kind, ChatRowKind::Answer { index, .. } if index == choice)
                })
            }),
        _ => None,
    };
    let row_idx = choice_row
        .or_else(|| {
            visible.clone().find(|&r| {
                let row = frame.layout.rows[r];
                row.block == selected && row.kind != ChatRowKind::Pad
            })
        })
        .or_else(|| visible.find(|&r| frame.layout.rows[r].block == selected))?;
    let screen_row = area
        .row
        .saturating_add(u16::try_from(row_idx.saturating_sub(frame.view.top)).unwrap_or(0));
    let max_col = area.col.saturating_add(area.width.saturating_sub(1));
    let cursor_col = area.col.saturating_add(LEAD_COLS).min(max_col);
    Some((screen_row, cursor_col))
}

/// What a message was about, over its text.
fn put_subject(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    subject: &ChatSubject,
    look: BlockRow,
    theme: &UiTheme,
) {
    let accent = look.fg(theme.plugin_fg(PluginRole::Accent));
    let muted = look.fg(theme.plugin_fg(PluginRole::Muted));
    let spans = [
        (format!("{} ", subject.label), accent, CellModifiers::BOLD),
        (subject.text.clone(), muted, CellModifiers::NONE),
    ];
    let room = usize::from(area.width.saturating_sub(LEAD_COLS));
    if room > 0 {
        put_spans(grid, row, area.col + LEAD_COLS, &spans, room, look.bg);
    }
}

/// The task of block `index`, if it is one.
fn task_row<'a>(frame: &ChatFrame<'a>, index: usize, selected: bool) -> Option<TaskRow<'a>> {
    let block = &frame.blocks[index];
    let task = *frame.tasks.get(&index)?;
    let next = frame.blocks.get(index + 1);
    Some(TaskRow {
        kind: block.kind,
        task,
        text: &block.text,
        found: frame.matches.get(&index).map_or(&[][..], Vec::as_slice),
        last: next.is_none_or(|next| next.kind != ChatBlockKind::Subtask),
        selected,
        keys: frame.task_keys,
    })
}

/// The colors of a message of `kind`. While the user picks an answer on a full
/// block of color, that answer is the block, and not the message around it.
fn message_look(
    kind: ChatBlockKind,
    selected: bool,
    card: Option<&ChatCard<'_>>,
    theme: &UiTheme,
) -> BlockRow {
    let chosen = BlockRow::message(theme);
    let choosing = card.is_some_and(|card| matches!(card.state, ChatCardState::Choosing(_)));
    if selected && !(choosing && chosen.is_full()) {
        chosen
    } else if kind.is_panel() {
        BlockRow::plain(theme.chat_panel_bg())
    } else {
        BlockRow::plain(theme.bg)
    }
}

/// The bar on the left of a panel, of a selected block and of a marked one.
fn put_bar(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    (kind, look): (ChatBlockKind, BlockRow),
    marked: bool,
    theme: &UiTheme,
) {
    let selected = look.is_selected();
    if look.is_full() && !marked && area.width > 0 {
        return put_gap(grid, (row, area.col), look, theme.bg);
    }
    let bar = if marked {
        Some((MARK_BAR, theme.plugin_fg(PluginRole::Warn)))
    } else if kind.is_panel() {
        Some((PANEL_BAR, panel_bar(kind, theme)))
    } else {
        // A plain block shows its selection as a selected row of a box.
        selected.then_some((PANEL_BAR, theme.float_border_fg))
    };
    if let Some((bar, color)) = bar
        && area.width > 0
    {
        // Without colors a selected panel's bar is in reverse video.
        let mods = if selected {
            CellModifiers::MARKED
        } else {
            CellModifiers::NONE
        };
        grid.set_cell(row, area.col, bar, look.fg(color), look.bg, None, mods);
    }
}

/// A piece of the text of block `index`, after the mark of its first row.
fn put_row(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    frame: &ChatFrame<'_>,
    (index, first, range): (usize, bool, std::ops::Range<usize>),
    look: BlockRow,
    theme: &UiTheme,
) {
    let bg = look.bg;
    let block = &frame.blocks[index];
    let title = frame.cards.contains_key(&index) && range.start < title_end(&block.text);
    let care = title && block.kind == ChatBlockKind::Permission;
    let accent = theme.plugin_fg(accent_role(block.kind));
    let mark = match block.kind {
        ChatBlockKind::Agent => Some((DOT, theme.fg, CellModifiers::NONE)),
        ChatBlockKind::Tool => Some((TOOL_MARK, accent, CellModifiers::NONE)),
        ChatBlockKind::TurnMeta => Some((TURN_MARK, accent, CellModifiers::NONE)),
        ChatBlockKind::Warning => Some((WARN_MARK, accent, CellModifiers::BOLD)),
        _ => None,
    };
    if let (Some((mark, color, mark_mods)), true) = (mark, first)
        && area.width > LEAD_COLS
    {
        let col = area.col.saturating_add(LEAD_COLS);
        grid.set_cell(row, col, mark, look.fg(color), bg, None, mark_mods);
    }
    let (fg, mut mods) = text_style(block.kind, first || title, theme);
    let fg = look.fg(fg);
    if look.is_selected() && first {
        mods |= CellModifiers::BOLD;
    }
    let mut lead = text_col(block.kind);
    if care {
        if first {
            put_care_mark(grid, (row, area), lead, (fg, bg));
        }
        lead += CARE_COLS;
    }
    let found = frame.matches.get(&index).map_or(&[][..], Vec::as_slice);
    put_text(
        grid,
        (row, area.col.saturating_add(lead)),
        (&block.text, range, found),
        area.width.saturating_sub(lead),
        (fg, bg, mods),
        theme,
    );
}

/// The `▲` before the title of a permission that waits, so that the colour
/// is not its only sign.
fn put_care_mark(grid: &mut CellGrid, (row, area): (u16, Rect), at: u16, (fg, bg): (Color, Color)) {
    let mark = [(CARE_MARK.to_owned(), fg, CellModifiers::BOLD)];
    let room = usize::from(area.width.saturating_sub(at));
    put_spans(grid, row, area.col.saturating_add(at), &mark, room, bg);
}

fn fill(grid: &mut CellGrid, row: u16, area: Rect, bg: Color) {
    for col in area.col..area.col + area.width {
        grid.set_cell(row, col, " ", bg, bg, None, CellModifiers::NONE);
    }
}

/// Puts bytes `range` of `text` at `(row, col)`, at most `max` cells, with
/// the search matches in `found` on the search colors. Returns how many cells
/// it took.
pub(super) fn put_text(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    (text, range, found): (&str, std::ops::Range<usize>, &[ChatMatch]),
    max: u16,
    (fg, bg, mods): (Color, Color, CellModifiers),
    theme: &UiTheme,
) -> usize {
    let mut used = 0usize;
    let mut search = MatchColors::new(theme);
    for (at, g) in text[range.clone()].grapheme_indices(true) {
        let at = range.start + at;
        let hit = found.iter().find(|m| m.start <= at && at < m.end);
        let (colors, mods) = match hit {
            Some(m) => {
                let (letter, block, marks) = search.of(m.current, fg);
                ((letter, block), mods | marks)
            }
            None => ((fg, bg), mods),
        };
        let (shown, (fg, bg)) = shown_cells(g, colors, theme);
        let w = shown.width();
        if used + w > usize::from(max) {
            break;
        }
        for (off, piece, _) in cells(&shown) {
            let c = col + u16::try_from(used + off).unwrap_or(u16::MAX);
            grid.set_cell(row, c, piece, fg, bg, None, mods);
        }
        used += w;
    }
    used
}

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "chat_a11y_tests.rs"]
mod a11y_tests;
