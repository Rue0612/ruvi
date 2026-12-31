//! The folders over a timeline: a row that stays on screen, and under it a
//! line joined to the open one, whose cards show below. Every color comes from
//! the theme (AGENTS.md rule 4).

use ruvi_core::flow::FlowStyle;
use ruvi_core::flow::map::{MapFolders, MapPlacement};
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;

use super::cards::{CardPlace, EDGE, draw_card, text_color};
use super::map::{Canvas, put, put_text};

/// Between the names of two folders that are off the screen.
const BETWEEN_NAMES: &str = "  ";
/// The line that joins a folder to the next one.
const JOIN: &str = "─";
/// The line under the folders, and where it meets the open one.
const LINE: &str = "━";
const LINE_UP: &str = "┻";

/// Draws `folders` at the top of `canvas`.
pub(super) fn draw_folders(
    folders: &MapFolders,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(open) = folders.open() else {
        return;
    };
    let canvas = Canvas {
        placement: MapPlacement::at((0, 0)),
        ..canvas
    };
    draw_names(folders, canvas, grid, theme);
    let muted = (
        theme.plugin_fg(PluginRole::Muted),
        theme.bg,
        CellModifiers::NONE,
    );
    for (at, folder) in folders.boxes.iter().enumerate() {
        draw_card((folder, CardPlace::Map), canvas, grid, theme);
        let next = folders.boxes.get(at + 1);
        let joined = folders.joined.get(at).is_some_and(|joined| *joined);
        if let Some(next) = next.filter(|_| joined) {
            let row = folder.y + folder.height / 2;
            for x in folder.x + folder.width..next.x {
                put(grid, canvas, (x, row), JOIN, muted);
            }
        }
    }
    let line = (
        text_color(FlowStyle::Accent, theme),
        theme.bg,
        CellModifiers::NONE,
    );
    let edge = usize::from(EDGE);
    let row = open.y + open.height;
    let ends = [open.x, open.x + open.width - 1];
    for x in edge..usize::from(canvas.rect.width).saturating_sub(edge) {
        let glyph = if ends.contains(&x) { LINE_UP } else { LINE };
        put(grid, canvas, (x, row), glyph, line);
    }
}

/// The names of the folders that don't fit, at the right end of the row over
/// them.
pub(super) fn draw_names(
    folders: &MapFolders,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let mut parts = Vec::new();
    if !folders.before.is_empty() {
        parts.push(format!("◂ {}", folders.before.join(BETWEEN_NAMES)));
    }
    if !folders.after.is_empty() {
        parts.push(format!("{} ▸", folders.after.join(BETWEEN_NAMES)));
    }
    let text = parts.join(BETWEEN_NAMES);
    let wide = u16::try_from(text.width()).unwrap_or(u16::MAX);
    let room = canvas.rect.width.saturating_sub(2 * EDGE);
    if canvas.rect.height == 0 || room == 0 {
        return;
    }
    let style = (
        text_color(FlowStyle::Ok, theme),
        theme.bg,
        CellModifiers::BOLD,
    );
    let start = canvas.rect.col + EDGE + room.saturating_sub(wide);
    let _ = put_text(grid, (canvas.rect.row, start), &text, room, style);
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
