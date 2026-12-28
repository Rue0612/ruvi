//! Terminal rendering, empty-state placeholders, and cursor-aware horizontal
//! scrolling for [`FileTree`].

use ruvi_core::display_map::grapheme_display_width;
use ruvi_core::git_signs::status::FileState;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_rounded_box, draw_selection_marker,
    file_icon, sanitize_text,
};

use super::{
    FileTree, FileTreeEntry, FloatGeometry, compute_float_geometry, display_width, fill_row,
    next_grapheme, write_sanitized_graphemes,
};

/// Overflow ellipsis for horizontally scrolled prompt input.
const SCROLL_ELLIPSIS: &str = "…";
/// The columns a Git mark takes at the right: a space, the mark, a space.
const MARK_COLS: usize = 3;

/// The color of a file that differs from Git.
fn state_color(theme: &UiTheme, state: FileState) -> Color {
    match state {
        FileState::Staged | FileState::Added | FileState::Untracked => theme.git.added,
        FileState::Modified => theme.git.changed,
        FileState::Deleted | FileState::Conflict => theme.git.deleted,
    }
}

/// The mark of a file that differs from Git: neo-tree's symbols with a Nerd
/// Font, letters without.
const fn state_mark(state: FileState, nerd_font: bool) -> &'static str {
    let (symbol, letter) = match state {
        FileState::Staged => ("\u{f046}", "S"),
        FileState::Added => ("\u{271a}", "A"),
        FileState::Untracked => ("\u{f128}", "?"),
        FileState::Modified => ("\u{f0131}", "M"),
        FileState::Deleted => ("\u{2716}", "D"),
        FileState::Conflict => ("\u{e727}", "!"),
    };
    if nerd_font { symbol } else { letter }
}

/// Left indentation for empty-state placeholders in the list area.
const EMPTY_STATE_INDENT: usize = 2;

struct PromptWindow {
    visible: String,
    has_left: bool,
    has_right: bool,
    cursor_col: usize,
}

fn collect_graphemes<'a>(s: &'a str, out: &mut Vec<(&'a str, usize)>) {
    let mut rest = s;
    while let Some((g, next)) = next_grapheme(rest) {
        rest = next;
        let w = grapheme_display_width(g, 0, 8);
        if w > 0 {
            out.push((g, w));
        }
    }
}

fn visible_prompt_window(
    prefix: &str,
    input: &str,
    cursor_byte: usize,
    inner_cols: usize,
) -> PromptWindow {
    let split = cursor_byte.min(input.len());
    let clean_before = sanitize_text(&input[..split]);
    let clean_after = sanitize_text(&input[split..]);
    let mut graphemes = Vec::new();
    collect_graphemes(clean_before.as_ref(), &mut graphemes);
    let cursor_idx = graphemes.len();
    collect_graphemes(clean_after.as_ref(), &mut graphemes);

    let prefix_w = display_width(prefix);
    let avail = inner_cols.saturating_sub(prefix_w);
    let total_w: usize = graphemes.iter().map(|(_, w)| *w).sum();
    let max_cursor_col = inner_cols.saturating_sub(1);

    if avail == 0 {
        return PromptWindow {
            visible: String::new(),
            has_left: false,
            has_right: false,
            cursor_col: max_cursor_col,
        };
    }

    let len = graphemes.len();
    let fits_without_scroll = total_w < avail || (total_w == avail && cursor_idx < len);
    let (start, end) = if fits_without_scroll {
        (0, len)
    } else {
        let before_w: usize = graphemes[..cursor_idx].iter().map(|(_, w)| *w).sum();
        let cur_w = graphemes.get(cursor_idx).map_or(1, |(_, w)| *w);
        if before_w + cur_w < avail {
            let mut end = 0;
            let mut used = 0;
            while end < len && used + graphemes[end].1 < avail {
                used += graphemes[end].1;
                end += 1;
            }
            (0, end)
        } else {
            let tail_budget = avail
                .saturating_sub(1)
                .saturating_sub(usize::from(cursor_idx == len && avail > 1));
            let mut tail_start = len;
            let mut used = 0;
            while tail_start > 0 && used + graphemes[tail_start - 1].1 <= tail_budget {
                tail_start -= 1;
                used += graphemes[tail_start].1;
            }
            if tail_start <= cursor_idx {
                (tail_start, len)
            } else {
                let budget = avail.saturating_sub(2);
                let mut s = cursor_idx;
                let mut e = cursor_idx;
                let mut used = 0;
                if e < len && graphemes[e].1 <= budget {
                    used += graphemes[e].1;
                    e += 1;
                }
                let left_target = budget / 2;
                while s > 0 && used + graphemes[s - 1].1 <= budget && used < left_target {
                    s -= 1;
                    used += graphemes[s].1;
                }
                while e < len && used + graphemes[e].1 <= budget {
                    used += graphemes[e].1;
                    e += 1;
                }
                while s > 0 && used + graphemes[s - 1].1 <= budget {
                    s -= 1;
                    used += graphemes[s].1;
                }
                (s, e)
            }
        }
    };

    let has_left = start > 0;
    let has_right = end < len;
    let visible: String = graphemes[start..end].iter().map(|(g, _)| *g).collect();
    let before_cursor_w: usize = graphemes[start..cursor_idx.clamp(start, end)]
        .iter()
        .map(|(_, w)| *w)
        .sum();
    let cursor_col = prefix_w
        .saturating_add(usize::from(has_left))
        .saturating_add(before_cursor_w)
        .min(max_cursor_col);

    PromptWindow {
        visible,
        has_left,
        has_right,
        cursor_col,
    }
}

impl FileTree {
    /// Renders the rounded floating File Tree directly into `grid` using `theme`.
    ///
    /// Hides the terminal cursor while browsing (`!is_prompt_active()`) and places a
    /// [`CursorShape::Bar`] cursor at the active prompt input column when prompting.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open {
            return;
        }
        let (term_cols, term_rows) = (grid.width(), grid.height());
        if term_cols < 4 || term_rows < 4 {
            grid.set_cursor(None, CursorShape::Block);
            return;
        }

        let geom = compute_float_geometry(term_cols, term_rows);
        let title = self.box_title();
        draw_rounded_box(
            grid,
            geom.row,
            geom.col,
            geom.width,
            geom.height,
            Some(&title),
            theme.float_border_fg,
            theme.float_bg,
        );

        let inner_rows = usize::from(geom.height.saturating_sub(2));
        let inner_cols = usize::from(geom.width.saturating_sub(2));
        if inner_rows == 0 || inner_cols == 0 {
            grid.set_cursor(None, CursorShape::Block);
            return;
        }

        let bar_rows = self.bottom_bar_rows(inner_rows);
        let list_rows = inner_rows.saturating_sub(bar_rows);
        let start_col = geom.col.saturating_add(1);

        if self.entries.is_empty() && list_rows > 0 {
            let row = geom.row.saturating_add(1);
            if row < grid.height() {
                let indent = EMPTY_STATE_INDENT.min(inner_cols.saturating_sub(1));
                let msg = self.empty_state_message();
                fill_row(
                    grid,
                    row,
                    start_col,
                    inner_cols,
                    theme.gutter_fg,
                    theme.float_bg,
                );
                let _ = write_sanitized_graphemes(
                    grid,
                    row,
                    start_col,
                    indent,
                    inner_cols,
                    &msg,
                    theme.gutter_fg,
                    theme.float_bg,
                    CellModifiers::NONE,
                );
            }
        } else {
            let scroll = self.scroll_for(list_rows);
            for (vis_idx, entry) in self.entries.iter().skip(scroll).take(list_rows).enumerate() {
                let row = geom
                    .row
                    .saturating_add(1 + u16::try_from(vis_idx).unwrap_or(0));
                if row >= grid.height() {
                    break;
                }
                self.render_entry_row(
                    grid,
                    theme,
                    row,
                    start_col,
                    inner_cols,
                    entry,
                    scroll + vis_idx == self.selected,
                );
            }
        }

        if bar_rows > 0
            && self.render_bottom_bar(grid, theme, &geom, inner_cols, list_rows, bar_rows)
        {
            return;
        }

        grid.set_cursor(None, CursorShape::Block);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "entry row renderer takes grid, theme, coordinates, budget, entry, and selection"
    )]
    fn render_entry_row(
        &self,
        grid: &mut CellGrid,
        theme: &UiTheme,
        row: u16,
        start_col: u16,
        inner_cols: usize,
        entry: &FileTreeEntry,
        is_selected: bool,
    ) {
        let row_bg = if is_selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        fill_row(grid, row, start_col, inner_cols, theme.float_fg, row_bg);

        let marker_w =
            draw_selection_marker(grid, row, start_col, inner_cols, is_selected, row_bg, theme);
        let mut col_off = marker_w
            .saturating_add(entry.depth.saturating_mul(2))
            .min(inner_cols);

        let icon_fg = if entry.is_dir {
            theme.statusline_mode_bg
        } else {
            theme.file_icons.get(file_icon(&entry.name).1)
        };
        let name_fg = if entry.is_dir {
            theme.float_title_fg
        } else {
            theme.float_fg
        };
        let name_mods = if is_selected || entry.is_dir {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };

        let icon = self.entry_icon(entry);
        col_off = write_sanitized_graphemes(
            grid,
            row,
            start_col,
            col_off,
            inner_cols,
            &icon,
            icon_fg,
            row_bg,
            CellModifiers::NONE,
        );
        let state = self.git_state(entry);
        // The mark has its own place at the right, clear of the name.
        let name_cols = inner_cols.saturating_sub(state.map_or(0, |_| MARK_COLS));
        let name_fg = state.map_or(name_fg, |state| state_color(theme, state));
        let _ = write_sanitized_graphemes(
            grid,
            row,
            start_col,
            col_off,
            name_cols,
            &entry.name,
            name_fg,
            row_bg,
            name_mods,
        );
        if let Some(state) = state {
            let _ = write_sanitized_graphemes(
                grid,
                row,
                start_col,
                inner_cols.saturating_sub(MARK_COLS - 1),
                inner_cols,
                state_mark(state, self.have_nerd_font),
                state_color(theme, state),
                row_bg,
                CellModifiers::NONE,
            );
        }
    }

    /// How `entry` differs from Git: for a folder, its most telling file.
    fn git_state(&self, entry: &FileTreeEntry) -> Option<FileState> {
        let path = entry.path.strip_prefix(&self.root).ok()?;
        if entry.is_dir {
            self.git.folder(path)
        } else {
            self.git.file(path)
        }
    }

    fn render_bottom_bar(
        &self,
        grid: &mut CellGrid,
        theme: &UiTheme,
        geom: &FloatGeometry,
        inner_cols: usize,
        list_rows: usize,
        bar_rows: usize,
    ) -> bool {
        let start_col = geom.col.saturating_add(1);
        let first_bar_row = geom
            .row
            .saturating_add(1 + u16::try_from(list_rows).unwrap_or(0));
        if bar_rows == 2
            && let Some(err) = self.prompt_error()
            && first_bar_row < grid.height()
        {
            fill_row(
                grid,
                first_bar_row,
                start_col,
                inner_cols,
                theme.diagnostic_error_fg,
                theme.float_bg,
            );
            let _ = write_sanitized_graphemes(
                grid,
                first_bar_row,
                start_col,
                0,
                inner_cols,
                err,
                theme.diagnostic_error_fg,
                theme.float_bg,
                CellModifiers::NONE,
            );
        }

        let bottom_row = first_bar_row.saturating_add(u16::try_from(bar_rows - 1).unwrap_or(0));
        if bottom_row >= grid.height() {
            return false;
        }
        let fg = if self.prompt.is_none() && self.status_is_error {
            theme.diagnostic_error_fg
        } else {
            theme.cmdline_fg
        };
        fill_row(grid, bottom_row, start_col, inner_cols, fg, theme.float_bg);

        if let Some((prefix, input, cursor)) = self.active_text_prompt() {
            render_text_prompt_row(
                grid, theme, bottom_row, start_col, inner_cols, prefix, input, cursor,
            );
            return true;
        }

        let bar_text = self.format_bottom_bar_text();
        let _ = write_sanitized_graphemes(
            grid,
            bottom_row,
            start_col,
            0,
            inner_cols,
            &bar_text,
            fg,
            theme.float_bg,
            CellModifiers::NONE,
        );
        false
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "prompt row writer takes grid, theme, coordinates, budget, and active prompt parts"
)]
fn render_text_prompt_row(
    grid: &mut CellGrid,
    theme: &UiTheme,
    row: u16,
    start_col: u16,
    inner_cols: usize,
    prefix: &str,
    input: &str,
    cursor: usize,
) {
    let win = visible_prompt_window(prefix, input, cursor, inner_cols);
    let bg = theme.float_bg;
    let mut off = write_sanitized_graphemes(
        grid,
        row,
        start_col,
        0,
        inner_cols,
        prefix,
        theme.cmdline_fg,
        bg,
        CellModifiers::NONE,
    );
    if win.has_left {
        off = write_sanitized_graphemes(
            grid,
            row,
            start_col,
            off,
            inner_cols,
            SCROLL_ELLIPSIS,
            theme.gutter_fg,
            bg,
            CellModifiers::NONE,
        );
    }
    off = write_sanitized_graphemes(
        grid,
        row,
        start_col,
        off,
        inner_cols,
        &win.visible,
        theme.cmdline_fg,
        bg,
        CellModifiers::NONE,
    );
    if win.has_right {
        let _ = write_sanitized_graphemes(
            grid,
            row,
            start_col,
            off,
            inner_cols,
            SCROLL_ELLIPSIS,
            theme.gutter_fg,
            bg,
            CellModifiers::NONE,
        );
    }
    let cursor_col = start_col.saturating_add(u16::try_from(win.cursor_col).unwrap_or(0));
    grid.set_cursor(Some((row, cursor_col)), CursorShape::Bar);
}
