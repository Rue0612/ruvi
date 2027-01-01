//! Draws the [`FileTree`] in the shared box (decision 0099).

use ruvi_core::git_signs::FileState;
use ruvi_tui::ui::{
    Block, BlockRow, CellGrid, CellModifiers, Color, CursorShape, Span, UiTheme, diagnostic_fg,
    diagnostic_sign, draw_block, file_icon, put_spans, select_block_row,
};

use super::layout::Layout;
use super::{FileTree, FileTreeEntry, display_width, input};

/// Columns of each mark of a row, with the blank before it.
const MARK_COLS: u16 = 2;
/// One level of the lines that lead to a folder's entries.
const GUIDE: &str = "\u{2502} ";

impl FileTree {
    /// Draws the box over the dimmed editor into `grid` using `theme`.
    ///
    /// The terminal cursor is on the selected row, or a bar in the field
    /// that is being written.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open || !(self.side.is_docked() || self.side.has_keys()) {
            return;
        }
        let (cols, rows) = (grid.width(), grid.height());
        if cols < 4 || rows < 4 {
            grid.set_cursor(None, CursorShape::Block);
            return;
        }
        let layout = self.layout(cols, rows);
        let docked = self.side.is_docked();
        let title = self.box_title();
        let keys = if docked && !self.side.focused {
            Vec::new()
        } else {
            self.key_line()
        };
        let block = Block {
            title: &title,
            keys: &keys,
            airy: layout.airy,
            ..Block::default()
        };
        if !docked {
            grid.dim(theme);
        }
        draw_block(grid, layout.area, &block, theme);
        self.preview.draw(grid, layout.text, theme);
        self.render_filter(grid, theme, &layout);
        self.render_entries(grid, theme, &layout);
        self.render_notes(grid, theme, &layout);
    }

    fn render_entries(&self, grid: &mut CellGrid, theme: &UiTheme, layout: &Layout) {
        let list = layout.list;
        if self.entries.is_empty() {
            if list.height > 0 {
                let message = [(
                    self.empty_state_message(),
                    theme.readable(theme.gutter_fg, theme.block_bg()),
                    CellModifiers::NONE,
                )];
                let width = usize::from(list.width);
                put_spans(grid, list.row, list.col, &message, width, theme.block_bg());
            }
            return;
        }
        let scroll = self.scroll_for(usize::from(list.height));
        let shown = self.entries.iter().enumerate().skip(scroll);
        for (row, (index, entry)) in (list.row..list.row + list.height).zip(shown) {
            let selected = index == self.selected;
            let look = if selected {
                let look = select_block_row(grid, row, layout.row, theme);
                if self.prompt.is_none() && self.side.has_keys() {
                    let name = self.name_col(entry).min(list.width.saturating_sub(1));
                    grid.set_cursor(Some((row, list.col + name)), CursorShape::Block);
                }
                look
            } else {
                BlockRow::plain(theme.block_bg())
            };
            let mark = self.marks.of(&entry.path).map(|state| match state {
                FileState::Modified => ("M", theme.git.changed),
                FileState::Added => ("A", theme.git.added),
                FileState::Untracked => ("?", theme.git.added),
            });
            let problem = self.problems.of(entry);
            let marks = match (problem, mark) {
                (Some(_), _) => 2,
                (None, Some(_)) => 1,
                (None, None) => 0,
            };
            let room = list.width.saturating_sub(marks * MARK_COLS);
            let spans = self.entry_spans(entry, look, mark.map(|(_, color)| color), theme);
            put_spans(grid, row, list.col, &spans, usize::from(room), look.bg);
            if let Some((letter, color)) = mark
                && list.width >= MARK_COLS
            {
                let span = [(letter.to_owned(), color, CellModifiers::BOLD)];
                look.put(grid, (row, list.col + list.width - 1), &span, 1);
            }
            // Before the column of the Git marks, so that each kind is in line.
            if let Some(severity) = problem
                && list.width >= 2 * MARK_COLS
            {
                let sign = diagnostic_sign(severity, theme).to_string();
                let span = [(sign, diagnostic_fg(severity, theme), CellModifiers::BOLD)];
                let col = list.col + list.width - 1 - MARK_COLS;
                look.put(grid, (row, col), &span, 1);
            }
        }
    }

    /// Columns before the name of an entry. The cursor goes after them: an icon
    /// may be drawn wider than its cell, and the cursor would cut it.
    pub(super) fn name_col(&self, entry: &FileTreeEntry) -> u16 {
        let lines = entry.depth.saturating_mul(display_width(GUIDE));
        let before = lines.saturating_add(display_width(&self.entry_icon(entry)));
        u16::try_from(before).unwrap_or(u16::MAX)
    }

    /// The lines, icon and name of an entry, with what the filter found.
    fn entry_spans(
        &self,
        entry: &FileTreeEntry,
        look: BlockRow,
        mark_fg: Option<Color>,
        theme: &UiTheme,
    ) -> Vec<Span> {
        let icon_fg = if entry.is_dir {
            theme.file_icons.folder.unwrap_or(theme.statusline_mode_bg)
        } else {
            theme.file_icons.get(file_icon(&entry.name).1)
        };
        let name_fg = if entry.is_dir {
            theme.float_title_fg
        } else {
            mark_fg.unwrap_or(theme.float_fg)
        };
        let (icon_fg, name_fg) = (look.fg(icon_fg), look.fg(name_fg));
        let selected = look.is_selected();
        let mods = if selected {
            CellModifiers::BOLD | CellModifiers::MARKED
        } else if entry.is_dir {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        let base = if selected {
            CellModifiers::MARKED
        } else {
            CellModifiers::NONE
        };
        let mut spans = vec![
            (
                GUIDE.repeat(entry.depth),
                look.line_fg(theme.gutter_fg),
                base,
            ),
            (self.entry_icon(entry), icon_fg, look.weight(base)),
        ];
        match found(&entry.name, &self.filter_query) {
            Some((start, end)) => spans.extend([
                (entry.name[..start].to_owned(), name_fg, mods),
                (
                    entry.name[start..end].to_owned(),
                    look.found_fg(theme.found_fg(theme.float_border_fg)),
                    mods | CellModifiers::BOLD,
                ),
                (entry.name[end..].to_owned(), name_fg, mods),
            ]),
            None => spans.push((entry.name.clone(), name_fg, mods)),
        }
        spans
    }

    /// The filter field, with how much it found.
    fn render_filter(&self, grid: &mut CellGrid, theme: &UiTheme, layout: &Layout) {
        let Some(row) = layout.filter else {
            return;
        };
        let (col, width) = (layout.list.col, layout.list.width);
        fill_row(
            grid,
            row,
            col,
            usize::from(width),
            theme.float_fg,
            theme.float_bg,
        );
        let count = self.filter_count();
        let count_cols = u16::try_from(display_width(&count)).unwrap_or(width);
        let room = width.saturating_sub(count_cols.saturating_add(2));
        let at = col + width.saturating_sub(count_cols + 1);
        let span = [(
            count,
            theme.readable(theme.gutter_fg, theme.float_bg),
            CellModifiers::NONE,
        )];
        put_spans(
            grid,
            row,
            at,
            &span,
            usize::from(count_cols),
            theme.float_bg,
        );
        if let Some((_, text, cursor)) = self.filter_prompt() {
            input::render_text_prompt_row(
                grid,
                theme,
                row,
                col,
                usize::from(room),
                "",
                text,
                cursor,
                theme.float_bg,
            );
        } else {
            let span = [(
                self.filter_query.clone(),
                theme.float_fg,
                CellModifiers::NONE,
            )];
            put_spans(grid, row, col, &span, usize::from(room), theme.float_bg);
        }
    }

    /// The prompt, its error or the status message, under the entries.
    fn render_notes(&self, grid: &mut CellGrid, theme: &UiTheme, layout: &Layout) {
        if layout.note_rows == 0 {
            return;
        }
        let (col, width) = (layout.list.col, usize::from(layout.list.width));
        let bg = theme.block_bg();
        if let Some(error) = self.prompt_error() {
            let span = [(
                error.to_owned(),
                theme.diagnostic_error_fg,
                CellModifiers::NONE,
            )];
            put_spans(grid, layout.note, col, &span, width, bg);
        }
        let row = layout.note + layout.note_rows - 1;
        if let Some((prefix, text, cursor)) = self.path_prompt() {
            input::render_text_prompt_row(grid, theme, row, col, width, prefix, text, cursor, bg);
            return;
        }
        let fg = if self.prompt.is_none() && self.status_is_error {
            theme.diagnostic_error_fg
        } else {
            theme.cmdline_fg
        };
        let lines = self.note_lines(layout.list.width);
        for (row, line) in (layout.note..layout.note + layout.note_rows).zip(lines) {
            put_spans(
                grid,
                row,
                col,
                &[(line, fg, CellModifiers::NONE)],
                width,
                bg,
            );
        }
    }
}

/// Where `query` is in `name`, ignoring case, when the bytes line up.
fn found(name: &str, query: &str) -> Option<(usize, usize)> {
    if query.is_empty() {
        return None;
    }
    let start = name.to_lowercase().find(&query.to_lowercase())?;
    let end = start + query.len();
    let part = name.get(start..end)?;
    (part.to_lowercase() == query.to_lowercase()).then_some((start, end))
}

fn fill_row(grid: &mut CellGrid, row: u16, col: u16, cols: usize, fg: Color, bg: Color) {
    for offset in 0..cols {
        let c = col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        if c >= grid.width() {
            break;
        }
        grid.set_cell_with_char(row, c, ' ', fg, bg, None, CellModifiers::NONE);
    }
}
