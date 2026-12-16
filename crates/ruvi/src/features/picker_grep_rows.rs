//! Rows of the picker's live text search.

use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, file_icon};

use super::super::file_tree::write_sanitized_graphemes;
use super::Picker;
use crate::grep::{GrepHit, Needle};

impl Picker {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_grep_rows(
        &self,
        grid: &mut CellGrid,
        theme: &UiTheme,
        (top, base_col): (u16, u16),
        inner_cols: usize,
        list_rows: usize,
        scroll: usize,
    ) {
        for (vis, hit) in self
            .grep
            .hits
            .iter()
            .skip(scroll)
            .take(list_rows)
            .enumerate()
        {
            let row = top + 2 + u16::try_from(vis).unwrap_or(0);
            let bg = if scroll + vis == self.selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            for off in 0..inner_cols {
                let c = base_col + u16::try_from(off).unwrap_or(0);
                grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
            }
            let Some(file) = self.index.file(hit.file) else {
                continue;
            };
            let mut off = 0;
            let mut put = |text: &str, fg, mods, off: &mut usize| {
                *off = write_sanitized_graphemes(
                    grid, row, base_col, *off, inner_cols, text, fg, bg, mods,
                );
            };
            if self.have_nerd_font {
                let name = file.rsplit('/').next().unwrap_or(file);
                let (glyph, kind) = file_icon(name);
                put(
                    &format!("{glyph} "),
                    theme.file_icons.get(kind),
                    CellModifiers::NONE,
                    &mut off,
                );
            }
            put(file, theme.float_fg, CellModifiers::NONE, &mut off);
            put(
                &format!(":{}  ", hit.row + 1),
                theme.gutter_fg,
                CellModifiers::NONE,
                &mut off,
            );
            Self::put_hit_text(hit, self.needle.as_ref(), theme, &mut |t, fg, m| {
                put(t, fg, m, &mut off);
            });
        }
    }

    fn put_hit_text(
        hit: &GrepHit,
        needle: Option<&Needle>,
        theme: &UiTheme,
        put: &mut dyn FnMut(&str, ruvi_tui::ui::Color, CellModifiers),
    ) {
        let len = needle.map_or(0, Needle::len);
        match hit.match_start {
            Some(start) if len > 0 && start + len <= hit.text.len() => {
                put(&hit.text[..start], theme.float_fg, CellModifiers::NONE);
                put(
                    &hit.text[start..start + len],
                    theme.statusline_mode_bg,
                    CellModifiers::BOLD,
                );
                put(
                    &hit.text[start + len..],
                    theme.float_fg,
                    CellModifiers::NONE,
                );
            }
            _ => put(&hit.text, theme.float_fg, CellModifiers::NONE),
        }
    }
}
