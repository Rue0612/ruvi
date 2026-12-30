//! The line of work that goes on apart from the chat (decision 0114): a mark
//! for its state, who does it, its title and the state in words. A branch
//! hangs from the message above it.

use ruvi_core::chat::layout_cols::{BRANCH_COLS, LEAD_COLS, MARK_COLS, text_col};
use ruvi_core::chat::{ChatBlockKind, ChatMatch, ChatRowKind, ChatTask, ChatTaskState};
use ruvi_core::layout::Rect;

use crate::ui::block::{KeyHint, put_keys_on};
use crate::ui::chat::put_text;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{put_spans, width};
use crate::ui::{Color, PluginRole, UiTheme};

/// The lines from the message above to a branch, and to the last one.
const BRANCH: &str = "├─";
const LAST_BRANCH: &str = "╰─";
/// The mark of work that goes on or waits, as of the agent's text.
pub(super) const DOT: &str = "●";
const DONE: &str = "✓";
const FAILED: &str = "✗";
const STOPPED: &str = "■";
const ELLIPSIS: &str = "…";
/// Cells between the name, the title and the note.
const GAP: usize = 2;
/// What the key to the map does.
const MAP: &str = "map";

/// The user's keys that work on a task, `None` for one taken away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatTaskKeys {
    /// Opens the selected message.
    pub open: Option<String>,
    /// Goes to the map.
    pub map: Option<String>,
}

/// One task as a frame draws it.
#[derive(Clone, Copy, Debug)]
pub(super) struct TaskRow<'a> {
    pub kind: ChatBlockKind,
    pub task: &'a ChatTask,
    /// The block's text, the title in it, and the search matches there.
    pub text: &'a str,
    pub found: &'a [ChatMatch],
    /// Whether no other branch follows.
    pub last: bool,
    pub selected: bool,
    pub keys: &'a ChatTaskKeys,
}

/// The mark of `state` and the role of its color.
const fn mark(state: ChatTaskState) -> (&'static str, PluginRole) {
    match state {
        ChatTaskState::Working => (DOT, PluginRole::Info),
        ChatTaskState::Waiting => (DOT, PluginRole::Warn),
        ChatTaskState::Done => (DONE, PluginRole::Ok),
        ChatTaskState::Failed => (FAILED, PluginRole::Error),
        ChatTaskState::Stopped => (STOPPED, PluginRole::Muted),
    }
}

/// The role of the note's color: what ended needs no color of its own.
const fn note_role(state: ChatTaskState) -> PluginRole {
    match state {
        ChatTaskState::Done | ChatTaskState::Stopped => PluginRole::Muted,
        ChatTaskState::Working | ChatTaskState::Waiting | ChatTaskState::Failed => mark(state).1,
    }
}

/// Draws `line`, a row of `shown` at screen row `row` of the chat's `area`.
pub(super) fn render_task_row(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    line: ChatRowKind,
    shown: &TaskRow<'_>,
    bg: Color,
    theme: &UiTheme,
) {
    match line {
        ChatRowKind::Text { start, end, .. } => {
            put_branch(grid, (row, area), shown, bg, theme);
            put_line(grid, (row, area), (start, end), shown, bg, theme);
        }
        ChatRowKind::Hint if shown.selected => {
            let (open, map) = (shown.keys.open.as_deref(), shown.keys.map.as_deref());
            let does = shown.task.open.as_str();
            let mut keys: Vec<KeyHint<'_>> = Vec::new();
            keys.extend(open.filter(|_| !does.is_empty()).map(|k| (k, does)));
            keys.extend(map.map(|k| (k, MAP)));
            let lead = text_col(shown.kind);
            let room = usize::from(area.width.saturating_sub(lead));
            put_keys_on(
                grid,
                (row, area.col.saturating_add(lead)),
                &keys,
                room,
                bg,
                theme,
            );
        }
        _ => {}
    }
}

fn put_branch(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    shown: &TaskRow<'_>,
    bg: Color,
    theme: &UiTheme,
) {
    if shown.kind != ChatBlockKind::Subtask {
        return;
    }
    let line = if shown.last { LAST_BRANCH } else { BRANCH };
    let muted = theme.plugin_fg(PluginRole::Muted);
    let room = usize::from(area.width.saturating_sub(LEAD_COLS).min(BRANCH_COLS));
    let span = [(line.to_owned(), muted, CellModifiers::NONE)];
    put_spans(
        grid,
        row,
        area.col.saturating_add(LEAD_COLS),
        &span,
        room,
        bg,
    );
}

/// The mark, the name, the title cut to the room left, and the note against
/// the right side. A chat too narrow for the name and the note has no note.
fn put_line(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    (start, end): (usize, usize),
    shown: &TaskRow<'_>,
    bg: Color,
    theme: &UiTheme,
) {
    let task = shown.task;
    let lead = text_col(shown.kind);
    let at = |cells: usize| {
        let cells = u16::try_from(cells).unwrap_or(u16::MAX);
        area.col.saturating_add(lead).saturating_add(cells)
    };
    let (sign, role) = mark(task.state);
    let room = usize::from(area.width.saturating_sub(lead));
    if room == 0 {
        return;
    }
    let sign = [(sign.to_owned(), theme.plugin_fg(role), CellModifiers::NONE)];
    put_spans(grid, row, at(0).saturating_sub(MARK_COLS), &sign, 1, bg);
    let name = [(task.name.clone(), theme.fg, CellModifiers::BOLD)];
    put_spans(grid, row, at(0), &name, room, bg);

    // The note ends as far from the right side as the lines start from the left.
    let mut room = room.saturating_sub(usize::from(LEAD_COLS));
    let named = width(&task.name) + GAP;
    let note = width(&task.note);
    if note > 0 && named + note <= room {
        let fg = theme.plugin_fg(note_role(task.state));
        let span = [(task.note.clone(), fg, CellModifiers::NONE)];
        put_spans(grid, row, at(room - note), &span, note, bg);
        room -= note + GAP;
    }
    let room = room.saturating_sub(named);
    let cut = width(&shown.text[start..end]) > room;
    let shown_cells = if cut { room.saturating_sub(1) } else { room };
    let used = put_text(
        grid,
        (row, at(named)),
        (shown.text, start..end, shown.found),
        u16::try_from(shown_cells).unwrap_or(u16::MAX),
        (theme.fg, bg, CellModifiers::NONE),
        theme,
    );
    if cut && room > 0 {
        let span = [(ELLIPSIS.to_owned(), theme.fg, CellModifiers::NONE)];
        put_spans(grid, row, at(named + used), &span, 1, bg);
    }
}

#[cfg(test)]
#[path = "chat_task_tests.rs"]
mod tests;
