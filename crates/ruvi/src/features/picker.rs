//! File picker (`<leader>sf`), after snacks.nvim's `files` picker.
//!
//! A rounded float with an input line and a fuzzy-ranked list of the project's
//! files. The file index (ignore rules, hidden files) and the ranking come from
//! [`crate::file_index`], which the file tree shares. The index is scanned when
//! the picker opens, never at startup.
//!
//! `<leader>sg` opens the same float as a live text search over the project
//! ([`crate::grep`]): every keystroke searches the files for the typed text and
//! `<CR>` jumps to the line.
//!
//! Keys: type to filter, `<C-n>`/`<C-p>` or `<Down>`/`<Up>` to move, `<CR>` to
//! open, `<C-t>` to reveal the file in the file tree, `<C-u>` clears the query,
//! `<C-w>` deletes a word, `<Esc>`/`<C-c>` closes.

use std::cell::Cell;
use std::path::PathBuf;

use ruvi_core::list_scroll::{default_scrolloff, editor_scrolloff, list_scroll};
use ruvi_modal::{CommandId, KeyCode, KeyPress};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, CursorShape, MouseEvent, MouseKind, UiTheme, draw_rounded_box,
    file_icon,
};

use super::file_tree::{display_width, write_sanitized_graphemes};
use crate::file_index::{FileIndex, Ranker};
use crate::grep::{self, GrepHit, GrepResults, Needle};
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "picker";
/// Command that opens the file picker.
pub const FILES_COMMAND: &str = "picker.files";
/// Command that opens the live text search.
pub const GREP_COMMAND: &str = "picker.grep";
/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: usize = 3;

/// Lifecycle spec: loaded on the first `picker.*` command.
#[must_use]
pub fn plugin_spec(root: PathBuf, have_nerd_font: bool) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("picker"),
        factory: Box::new(move || Box::new(Picker::new(root, have_nerd_font))),
    }
}

/// What the picker is searching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Files,
    Grep,
}

/// The built-in file picker and live text search.
pub struct Picker {
    source: Source,
    needle: Option<Needle>,
    grep: GrepResults,
    root: PathBuf,
    have_nerd_font: bool,
    open: bool,
    index: FileIndex,
    ranker: Ranker,
    query: String,
    /// Indices into `index`, best match first.
    hits: Vec<usize>,
    selected: usize,
    /// First visible row, kept by each draw so the view stays put while the
    /// selection moves inside it.
    scroll: Cell<usize>,
    /// The editor's `scrolloff`, kept around the selection.
    scrolloff: usize,
}

impl Picker {
    /// Creates a closed picker for the project at `root`.
    #[must_use]
    pub fn new(root: PathBuf, have_nerd_font: bool) -> Self {
        Self {
            source: Source::Files,
            needle: None,
            grep: GrepResults::default(),
            root,
            have_nerd_font,
            open: false,
            index: FileIndex::default(),
            ranker: Ranker::new(),
            query: String::new(),
            hits: Vec::new(),
            selected: 0,
            scroll: Cell::new(0),
            scrolloff: default_scrolloff(),
        }
    }

    /// `true` while the picker is showing.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The text typed so far.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Relative paths of the current matches, best first.
    #[must_use]
    pub fn visible_files(&self) -> Vec<&str> {
        self.hits
            .iter()
            .filter_map(|&i| self.index.file(i))
            .collect()
    }

    /// `true` when showing the live text search.
    #[must_use]
    pub fn is_grep(&self) -> bool {
        self.source == Source::Grep
    }

    /// Matching lines of the text search as `(path, 1-based line)`, in order.
    #[must_use]
    pub fn grep_lines(&self) -> Vec<(&str, usize)> {
        self.grep
            .hits
            .iter()
            .filter_map(|h| self.index.file(h.file).map(|f| (f, h.row + 1)))
            .collect()
    }

    /// Number of rows in the list.
    fn len(&self) -> usize {
        match self.source {
            Source::Files => self.hits.len(),
            Source::Grep => self.grep.hits.len(),
        }
    }

    /// Index of the highlighted match.
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// Scans the project and shows the picker with an empty query.
    pub fn open(&mut self) {
        self.source = Source::Files;
        self.index = FileIndex::scan(&self.root, false);
        self.query.clear();
        self.selected = 0;
        self.scroll.set(0);
        self.open = true;
        self.refilter();
    }

    /// Scans the project and shows the live text search with an empty query.
    pub fn open_grep(&mut self) {
        self.open();
        self.source = Source::Grep;
        self.hits = Vec::new();
        self.needle = None;
        self.grep = GrepResults::default();
    }

    /// Hides the picker and frees the index.
    pub fn close(&mut self) {
        self.open = false;
        self.index = FileIndex::default();
        self.hits = Vec::new();
        self.needle = None;
        self.grep = GrepResults::default();
    }

    fn refilter(&mut self) {
        match self.source {
            Source::Files => self.hits = self.ranker.rank(&self.index, &self.query),
            Source::Grep => self.regrep(),
        }
        self.selected = 0;
        self.scroll.set(0);
    }

    fn regrep(&mut self) {
        let Some(needle) = Needle::new(&self.query) else {
            self.needle = None;
            self.grep = GrepResults::default();
            return;
        };
        // A longer query can only match where the shorter one did, unless that
        // search was cut short.
        let narrow = self
            .needle
            .as_ref()
            .is_some_and(|old| old.narrows_to(&needle) && !self.grep.truncated);
        let only = narrow.then(|| self.grep.files.clone());
        self.grep = grep::search(&self.index, &needle, only.as_deref());
        self.needle = Some(needle);
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(len - 1);
    }

    fn selected_path(&self) -> Option<PathBuf> {
        match self.source {
            Source::Files => self
                .hits
                .get(self.selected)
                .and_then(|&i| self.index.path(i)),
            Source::Grep => self
                .grep
                .hits
                .get(self.selected)
                .and_then(|h| self.index.path(h.file)),
        }
    }

    fn delete_word(&mut self) {
        let trimmed = self.query.trim_end().len();
        self.query.truncate(trimmed);
        let cut = self.query.rfind(' ').map_or(0, |i| i + 1);
        self.query.truncate(cut);
    }

    fn handle_key_inner(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::Char('c') if ctrl => self.close(),
            KeyCode::Enter => {
                if let Some(path) = self.selected_path() {
                    let target = (self.source == Source::Grep)
                        .then(|| self.grep.hits.get(self.selected).map(|h| (h.row, h.col)))
                        .flatten();
                    self.close();
                    cx.request(match target {
                        Some((row, col)) => HostRequest::OpenFileAt { path, row, col },
                        None => HostRequest::OpenFile(path),
                    });
                }
            }
            KeyCode::Char('t') if ctrl => {
                if let Some(path) = self.selected_path() {
                    self.close();
                    cx.request(HostRequest::RevealInTree(path));
                }
            }
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_selection(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_selection(-1),
            KeyCode::Backspace => {
                if self.query.pop().is_some() {
                    self.refilter();
                }
            }
            KeyCode::Char('u') if ctrl => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.refilter();
                }
            }
            KeyCode::Char('w') if ctrl => {
                let before = self.query.len();
                self.delete_word();
                if self.query.len() != before {
                    self.refilter();
                }
            }
            KeyCode::Char(ch) if !ctrl && !key.modifiers.alt && !ch.is_control() => {
                self.query.push(ch);
                self.refilter();
            }
            _ => {}
        }
    }

    fn geometry(cols: u16, rows: u16) -> (u16, u16, u16, u16) {
        let width = (u32::from(cols) * 80 / 100)
            .clamp(20, 120)
            .min(u32::from(cols)) as u16;
        let height = (u32::from(rows) * 80 / 100)
            .clamp(6, 40)
            .min(u32::from(rows)) as u16;
        (
            rows.saturating_sub(height) / 2,
            cols.saturating_sub(width) / 2,
            width,
            height,
        )
    }

    fn title(&self) -> String {
        if self.source == Source::Grep {
            if self.index.is_truncated() {
                " Grep (first 100000 files) ".to_owned()
            } else {
                " Grep ".to_owned()
            }
        } else if self.index.is_truncated() {
            " Files (first 100000) ".to_owned()
        } else {
            " Files ".to_owned()
        }
    }

    /// First visible row of a list showing `rows` rows; remembered for the next draw.
    fn scroll_for(&self, rows: usize) -> usize {
        let (stored, total) = (self.scroll.get(), self.len());
        let scroll = list_scroll(stored, self.selected, total, rows, self.scrolloff);
        self.scroll.set(scroll);
        scroll
    }

    /// Draws the picker into `grid`.
    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open {
            return;
        }
        let (cols, rows) = (grid.width(), grid.height());
        if cols < 8 || rows < 4 {
            return;
        }
        let (top, left, width, height) = Self::geometry(cols, rows);
        draw_rounded_box(
            grid,
            top,
            left,
            width,
            height,
            Some(&self.title()),
            theme.float_border_fg,
            theme.float_bg,
        );
        let inner_cols = usize::from(width.saturating_sub(2));
        let inner_rows = usize::from(height.saturating_sub(2));
        if inner_cols == 0 || inner_rows < 2 {
            return;
        }
        let base_col = left + 1;

        // Input row: `> query` with the match count on the right.
        let input_row = top + 1;
        let prompt = "> ";
        let count = match self.source {
            Source::Files => format!("{}/{}", self.hits.len(), self.index.len()),
            Source::Grep if self.grep.truncated => format!("{}+", self.grep.hits.len()),
            Source::Grep => format!("{}", self.grep.hits.len()),
        };
        let after_prompt = write_sanitized_graphemes(
            grid,
            input_row,
            base_col,
            0,
            inner_cols,
            prompt,
            theme.float_title_fg,
            theme.float_bg,
            CellModifiers::BOLD,
        );
        let query_end = write_sanitized_graphemes(
            grid,
            input_row,
            base_col,
            after_prompt,
            inner_cols,
            &self.query,
            theme.float_fg,
            theme.float_bg,
            CellModifiers::NONE,
        );
        let count_w = display_width(&count);
        if inner_cols > query_end + count_w + 1 {
            write_sanitized_graphemes(
                grid,
                input_row,
                base_col,
                inner_cols - count_w,
                inner_cols,
                &count,
                theme.gutter_fg,
                theme.float_bg,
                CellModifiers::NONE,
            );
        }

        let list_rows = inner_rows - 1;
        let scroll = self.scroll_for(list_rows);
        if self.source == Source::Grep {
            self.render_grep_rows(grid, theme, (top, base_col), inner_cols, list_rows, scroll);
            let cursor_col =
                base_col + u16::try_from(query_end.min(inner_cols.saturating_sub(1))).unwrap_or(0);
            grid.set_cursor(Some((input_row, cursor_col)), CursorShape::Bar);
            return;
        }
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

        let cursor_col =
            base_col + u16::try_from(query_end.min(inner_cols.saturating_sub(1))).unwrap_or(0);
        grid.set_cursor(Some((input_row, cursor_col)), CursorShape::Bar);
    }
}

impl Picker {
    #[allow(clippy::too_many_arguments)]
    fn render_grep_rows(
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

impl Plugin for Picker {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, _cx: &mut PluginContext<'_>) -> bool {
        match cmd.as_str() {
            FILES_COMMAND => self.open(),
            GREP_COMMAND => self.open_grep(),
            _ => return false,
        }
        true
    }

    fn has_focus(&self) -> bool {
        self.open
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        self.scrolloff = editor_scrolloff(cx.editor);
        self.handle_key_inner(key, cx);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_selection(WHEEL_ROWS.cast_signed()),
            MouseKind::ScrollUp => self.move_selection(-WHEEL_ROWS.cast_signed()),
            _ => return false,
        }
        self.scrolloff = editor_scrolloff(cx.editor);
        true
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        self.render_into_grid(grid, theme);
    }
}

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;
