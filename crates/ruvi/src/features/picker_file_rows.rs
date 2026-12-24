//! Rows of the file picker.

use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, file_icon};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::Picker;
use crate::file_index::Ranker;

impl Picker {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_file_rows(
        &self,
        grid: &mut CellGrid,
        theme: &UiTheme,
        (top, base_col): (u16, u16),
        inner_cols: usize,
        list_rows: usize,
        scroll: usize,
    ) {
        let mut ranker = Ranker::new();
        for (vis, &file_idx) in self.hits.iter().skip(scroll).take(list_rows).enumerate() {
            let Some(file) = self.index.file(file_idx) else {
                continue;
            };
            let row = top + 2 + u16::try_from(vis).unwrap_or(0);
            let is_selected = scroll + vis == self.selected;
            let bg = if is_selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            for off in 0..inner_cols {
                let c = base_col + u16::try_from(off).unwrap_or(0);
                grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
            }

            let name_start = file.rfind('/').map_or(0, |i| i + 1);
            let name = &file[name_start..];
            let mut off = 0;
            if self.have_nerd_font {
                let (glyph, kind) = file_icon(name);
                off = write_sanitized_graphemes(
                    grid,
                    row,
                    base_col,
                    off,
                    inner_cols,
                    &format!("{glyph} "),
                    theme.file_icons.get(kind),
                    bg,
                    CellModifiers::NONE,
                );
            }
            let matched = ranker.match_positions(file, &self.query);
            for (char_idx, (byte, ch)) in file.char_indices().enumerate() {
                let hit = matched.binary_search(&char_idx).is_ok();
                let (fg, mods) = match (hit, byte >= name_start) {
                    (true, _) => (theme.statusline_mode_bg, CellModifiers::BOLD),
                    (false, true) => (theme.float_fg, CellModifiers::NONE),
                    (false, false) => (theme.gutter_fg, CellModifiers::NONE),
                };
                let mut buf = [0u8; 4];
                let next = write_sanitized_graphemes(
                    grid,
                    row,
                    base_col,
                    off,
                    inner_cols,
                    ch.encode_utf8(&mut buf),
                    fg,
                    bg,
                    mods,
                );
                if next == off && display_width(ch.encode_utf8(&mut buf)) > 0 {
                    break;
                }
                off = next;
            }
        }
    }
}
