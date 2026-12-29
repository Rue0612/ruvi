//! Draws the harness chat (decision 0032) from its layout: panels with a
//! bar on the left, plain blocks indented, the selected block on its own
//! background. Every color comes from the theme; plugin text is drawn as
//! plain text.

use ruvi_core::chat::layout_cols::{CARE_COLS, LEAD_COLS, text_col, title_end};
use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::chat::{ChatBlock, ChatBlockKind, ChatLayout, ChatMatch, ChatRowKind, ChatView};
use ruvi_core::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::block::CARE_MARK;
use crate::ui::chat_card::{ChatCard, ChatCardState, render_card_row};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::put_spans;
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
        ChatBlockKind::Agent | ChatBlockKind::Notice => PluginRole::Muted,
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
    /// The questions that wait for an answer, by block.
    pub cards: &'a BTreeMap<usize, ChatCard<'a>>,
}

/// Draws the rows of `frame.layout` from `frame.view.top` into `area`.
pub fn render_chat(grid: &mut CellGrid, area: Rect, frame: &ChatFrame<'_>, theme: &UiTheme) {
    let ChatFrame {
        blocks,
        layout,
        view,
        matches,
        marked,
        cards,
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
        let bg = if line.kind == ChatRowKind::Gap {
            theme.bg
        } else if is_selected {
            theme.chat_selected_bg()
        } else if block.kind.is_panel() {
            theme.chat_panel_bg()
        } else {
            theme.bg
        };
        fill(grid, row, area, bg);
        if line.kind == ChatRowKind::Gap {
            continue;
        }
        let accent = theme.plugin_fg(accent_role(block.kind));
        let bar = if marked.contains(&line.block) {
            Some((MARK_BAR, theme.plugin_fg(PluginRole::Warn)))
        } else if block.kind.is_panel() {
            Some((PANEL_BAR, panel_bar(block.kind, theme)))
        } else {
            // A plain block shows its selection as a selected row of a box.
            is_selected.then_some((PANEL_BAR, theme.float_border_fg))
        };
        if let Some((bar, color)) = bar
            && area.width > 0
        {
            // Without colors a selected panel's bar is in reverse video.
            let mods = if is_selected {
                CellModifiers::MARKED
            } else {
                CellModifiers::NONE
            };
            grid.set_cell(row, area.col, bar, color, bg, None, mods);
        }
        let card = cards.get(&line.block);
        if let Some(card) = card {
            render_card_row(grid, (row, area), line.kind, card, bg, theme);
        }
        if let ChatRowKind::Text { first, start, end } = line.kind {
            let title = card.is_some() && start < title_end(&block.text);
            let care = title && block.kind == ChatBlockKind::Permission;
            let mark = match block.kind {
                ChatBlockKind::Tool => Some((TOOL_MARK, CellModifiers::NONE)),
                ChatBlockKind::TurnMeta => Some((TURN_MARK, CellModifiers::NONE)),
                ChatBlockKind::Warning => Some((WARN_MARK, CellModifiers::BOLD)),
                _ => None,
            };
            if let (Some((mark, mark_mods)), true) = (mark, first)
                && area.width > LEAD_COLS
            {
                grid.set_cell(
                    row,
                    area.col.saturating_add(LEAD_COLS),
                    mark,
                    accent,
                    bg,
                    None,
                    mark_mods,
                );
            }
            let (fg, mut mods) = text_style(block.kind, first || title, theme);
            if is_selected && first {
                mods |= CellModifiers::BOLD;
            }
            let mut lead = text_col(block.kind);
            if care {
                if first {
                    put_care_mark(grid, (row, area), lead, (fg, bg));
                }
                lead += CARE_COLS;
            }
            let col = area.col.saturating_add(lead);
            let found = matches.get(&line.block).map_or(&[][..], Vec::as_slice);
            put_text(
                grid,
                (row, col),
                (&block.text, start..end, found),
                area.width.saturating_sub(lead),
                (fg, bg, mods),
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
/// the search matches in `found` on the search colors.
fn put_text(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    (text, range, found): (&str, std::ops::Range<usize>, &[ChatMatch]),
    max: u16,
    (fg, bg, mods): (Color, Color, CellModifiers),
    theme: &UiTheme,
) {
    let mut used = 0usize;
    for (at, g) in text[range.clone()].grapheme_indices(true) {
        let at = range.start + at;
        let hit = found.iter().find(|m| m.start <= at && at < m.end);
        let (colors, mods) = match hit {
            Some(m) if m.current => (
                (theme.cursearch_fg, theme.cursearch_bg),
                mods | CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE,
            ),
            Some(_) => (
                (theme.search_fg, theme.search_bg),
                mods | CellModifiers::MARKED_SUBTLE,
            ),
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
}

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;
