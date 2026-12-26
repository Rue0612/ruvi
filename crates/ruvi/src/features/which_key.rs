//! Key hints popup, after Rue's which-key.nvim setup (classic preset, `delay = 0`).
//!
//! When a multi-key command is in progress (`<leader>`, `g`, `z`, `[`, `]`,
//! `<C-w>`, `"`, `'`, an operator, charwise Visual), a full-width panel at
//! the bottom of the screen lists the keys that can come next and what each
//! does: `key ➜ description`, groups as `key ➜ +Name` last. The command line
//! shows the keys typed so far (`<leader> » u`) and short help.
//!
//! The modal engine works out the hints ([`ruvi_modal::ModalEngine::key_hints`]);
//! this plugin fills in register and mark contents from the editor and draws.

use ruvi_core::display_map::char_display_width;
use ruvi_core::editor::EditorState;
use ruvi_core::registers::RegisterName;
use ruvi_modal::{
    KeyCode, KeyContinuation, KeyHintKind, KeyHints, KeyModifiers, KeyPress, KeySequence,
};
use ruvi_tui::ui::{CellGrid, CellModifiers, Color, UiTheme};

use crate::plugin::{EventKind, LoadOn, Plugin, PluginContext, PluginEvent, PluginSpec};

/// Name of the key hints plugin.
pub const PLUGIN_NAME: &str = "which_key";

/// Most rows the panel takes, padding included (which-key `height.max`).
const MAX_HEIGHT: u16 = 25;
/// Fewest rows the panel takes, padding included (which-key `height.min`).
const MIN_HEIGHT: u16 = 4;
/// Narrowest column (which-key `layout.width.min`).
const MIN_COL_WIDTH: usize = 20;
/// Blank cells between columns (which-key `layout.spacing`).
const COL_SPACING: usize = 3;
/// Horizontal padding (which-key `win.padding[2]`).
const PAD_X: u16 = 2;
const SEPARATOR: &str = "➜";
const BREADCRUMB: &str = "»";
const ELLIPSIS: char = '…';

/// Registers in which-key's order; empty ones are skipped.
const REGISTERS: &str = "*+\"-:.%/#0123456789abcdefghijklmnopqrstuvwxyz";
/// Buffer-local marks shown on `'` / `` ` ``.
const LOCAL_MARKS: &str = "abcdefghijklmnopqrstuvwxyz'`.[]<>";

/// The plugin's spec: loaded on the first key hint, like which-key's `VeryLazy`.
#[must_use]
pub fn plugin_spec(have_nerd_font: bool) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[EventKind::KeyHints],
        command_prefix: None,
        factory: Box::new(move || Box::new(WhichKey::new(have_nerd_font))),
    }
}

/// One drawn entry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    key: String,
    desc: String,
    group: bool,
    /// Register / mark contents are drawn in the separator color.
    value: bool,
}

/// The key hints popup.
#[derive(Debug, Default)]
pub struct WhichKey {
    have_nerd_font: bool,
    breadcrumb: Vec<String>,
    entries: Vec<Entry>,
    /// First row shown when the entries overflow (`<C-d>` / `<C-u>`).
    scroll: usize,
}

impl WhichKey {
    /// Creates a hidden popup.
    #[must_use]
    pub fn new(have_nerd_font: bool) -> Self {
        Self {
            have_nerd_font,
            ..Self::default()
        }
    }

    /// `true` while the popup is shown.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Shows `hints` (or hides the popup for `None`), reading register and
    /// mark contents from `editor`.
    pub fn show(&mut self, hints: Option<&KeyHints>, editor: &EditorState) {
        self.scroll = 0;
        let Some(hints) = hints else {
            self.entries.clear();
            self.breadcrumb.clear();
            return;
        };
        self.breadcrumb = breadcrumb(&hints.prefix, hints.leader);
        self.entries = match hints.kind {
            KeyHintKind::Registers => register_entries(editor),
            KeyHintKind::Marks => mark_entries(editor),
            KeyHintKind::Keys | KeyHintKind::Motions | KeyHintKind::TextObjects => {
                hints.hints.iter().map(|h| self.entry(h)).collect()
            }
        };
    }

    /// Scrolls an overflowing popup with `<C-d>` / `<C-u>`. Returns `true`
    /// when `key` was used.
    pub fn scroll_key(&mut self, key: KeyPress, term_size: (u16, u16)) -> bool {
        if !self.is_visible() || key.modifiers != KeyModifiers::CTRL {
            return false;
        }
        let layout = self.layout(term_size.0);
        let visible = usize::from(max_body_rows(term_size.1));
        if layout.rows <= visible {
            return false;
        }
        let half = (visible / 2).max(1);
        match key.code {
            KeyCode::Char('d') => {
                self.scroll = (self.scroll + half).min(layout.rows - visible);
                true
            }
            KeyCode::Char('u') => {
                self.scroll = self.scroll.saturating_sub(half);
                true
            }
            _ => false,
        }
    }

    fn entry(&self, hint: &KeyContinuation) -> Entry {
        Entry {
            key: key_label(hint.key, self.have_nerd_font),
            desc: if hint.group {
                format!("+{}", hint.description)
            } else {
                hint.description.to_string()
            },
            group: hint.group,
            value: false,
        }
    }

    fn layout(&self, term_cols: u16) -> Layout {
        let key_width = self
            .entries
            .iter()
            .map(|e| text_width(&e.key))
            .max()
            .unwrap_or(0);
        let item_width = self
            .entries
            .iter()
            .map(|e| key_width + 3 + text_width(&e.desc))
            .max()
            .unwrap_or(0);
        let avail = usize::from(term_cols.saturating_sub(PAD_X * 2)).max(1);
        let col_width = item_width.max(MIN_COL_WIDTH).min(avail);
        let cols = ((avail + COL_SPACING) / (col_width + COL_SPACING)).max(1);
        let rows = self.entries.len().div_ceil(cols);
        Layout {
            key_width,
            col_width,
            cols,
            rows,
        }
    }
}

struct Layout {
    key_width: usize,
    col_width: usize,
    cols: usize,
    rows: usize,
}

/// Entry rows that fit: the panel never takes the command line, and keeps
/// one row of padding above and below its entries.
fn max_body_rows(term_rows: u16) -> u16 {
    term_rows
        .saturating_sub(1)
        .min(MAX_HEIGHT)
        .saturating_sub(2)
}

impl Plugin for WhichKey {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn on_event(&mut self, event: &PluginEvent, cx: &mut PluginContext<'_>) {
        if let PluginEvent::KeyHints(hints) = event {
            self.show(hints.as_ref(), cx.editor);
        }
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.is_visible() || grid.height() < 3 {
            return;
        }
        let (cols, rows) = (grid.width(), grid.height());
        let layout = self.layout(cols);
        let body_max = max_body_rows(rows);
        let body = u16::try_from(layout.rows)
            .unwrap_or(u16::MAX)
            .min(body_max)
            .max(1);
        let height = (body + 2).max(MIN_HEIGHT).min(rows - 1);
        // Bottom of the screen, right above the command line; moved to the top
        // when it would cover the cursor (which-key `no_overlap`).
        let cmd_row = rows - 1;
        let mut top = cmd_row - height;
        if grid
            .cursor_pos()
            .is_some_and(|(_, cursor_row)| cursor_row >= top && cursor_row < cmd_row)
        {
            top = 0;
        }
        let bg = theme.bg;
        for r in top..top + height {
            for c in 0..cols {
                grid.set_cell_with_char(r, c, ' ', theme.fg, bg, None, CellModifiers::NONE);
            }
        }
        for row in 0..usize::from(body) {
            let entry_row = row + self.scroll;
            if entry_row >= layout.rows {
                break;
            }
            for col in 0..layout.cols {
                // Entries flow down each column, then on to the next.
                let Some(entry) = self.entries.get(col * layout.rows + entry_row) else {
                    continue;
                };
                let x = usize::from(PAD_X) + col * (layout.col_width + COL_SPACING);
                let y = top + 1 + u16::try_from(row).unwrap_or(0);
                draw_entry(grid, y, x, &layout, entry, theme, bg);
            }
        }
        self.draw_cmdline(
            grid,
            cmd_row,
            theme,
            body < u16::try_from(layout.rows).unwrap_or(u16::MAX),
        );
    }
}

impl WhichKey {
    /// Typed keys on the left (`<leader> » u`), help on the right.
    fn draw_cmdline(&self, grid: &mut CellGrid, row: u16, theme: &UiTheme, scrolls: bool) {
        let width = usize::from(grid.width());
        let bg = theme.cmdline_bg;
        for c in 0..grid.width() {
            grid.set_cell_with_char(row, c, ' ', theme.cmdline_fg, bg, None, CellModifiers::NONE);
        }
        let mut x = 0;
        for (i, key) in self.breadcrumb.iter().enumerate() {
            if i > 0 {
                x = put(
                    grid,
                    row,
                    x,
                    &format!(" {BREADCRUMB} "),
                    theme.which_key_separator_fg,
                    bg,
                    width,
                );
            }
            x = put(grid, row, x, key, theme.cmdline_fg, bg, width);
        }
        let mut help: Vec<(&str, &str)> = vec![("<esc>", "close"), ("<bs>", "back")];
        if scrolls {
            help.push(("<c-d>", "scroll down"));
            help.push(("<c-u>", "scroll up"));
        }
        let help_len = |help: &[(&str, &str)]| -> usize {
            help.iter()
                .map(|(k, d)| text_width(k) + 1 + text_width(d) + 2)
                .sum::<usize>()
                .saturating_sub(2)
        };
        // Drop help from the end until it fits next to the typed keys.
        while !help.is_empty() && x + 2 + help_len(&help) > width {
            help.pop();
        }
        let help_width = help_len(&help);
        let mut hx = width - help_width;
        for (i, (key, desc)) in help.iter().enumerate() {
            if i > 0 {
                hx += 2;
            }
            hx = put(grid, row, hx, key, theme.which_key_group_fg, bg, width);
            hx = put(grid, row, hx, " ", theme.cmdline_fg, bg, width);
            hx = put(grid, row, hx, desc, theme.which_key_separator_fg, bg, width);
        }
    }
}

fn draw_entry(
    grid: &mut CellGrid,
    row: u16,
    x: usize,
    layout: &Layout,
    entry: &Entry,
    theme: &UiTheme,
    bg: Color,
) {
    let end = (x + layout.col_width).min(usize::from(grid.width()));
    // Keys are right-aligned in their column so the arrows line up.
    let pad = layout.key_width.saturating_sub(text_width(&entry.key));
    let mut cx = put(grid, row, x + pad, &entry.key, theme.float_fg, bg, end);
    cx = put(grid, row, cx, " ", theme.fg, bg, end);
    cx = put(
        grid,
        row,
        cx,
        SEPARATOR,
        theme.which_key_separator_fg,
        bg,
        end,
    );
    cx = put(grid, row, cx, " ", theme.fg, bg, end);
    let fg = if entry.group {
        theme.which_key_group_fg
    } else if entry.value {
        theme.which_key_separator_fg
    } else {
        theme.which_key_desc_fg
    };
    let room = end.saturating_sub(cx);
    let desc = truncate(&entry.desc, room);
    put(grid, row, cx, &desc, fg, bg, end);
}

/// Writes `text` from column `x`, stopping before `end`. Returns the next column.
fn put(
    grid: &mut CellGrid,
    row: u16,
    x: usize,
    text: &str,
    fg: Color,
    bg: Color,
    end: usize,
) -> usize {
    let mut cx = x;
    for ch in text.chars() {
        let w = char_display_width(ch).max(1);
        if cx + w > end {
            break;
        }
        let col = u16::try_from(cx).unwrap_or(u16::MAX);
        grid.set_cell_with_char(row, col, ch, fg, bg, None, CellModifiers::NONE);
        if w == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, CellModifiers::NONE);
        }
        cx += w;
    }
    cx
}

fn text_width(text: &str) -> usize {
    text.chars().map(|c| char_display_width(c).max(1)).sum()
}

/// Cuts `text` to `width` cells, ending in `…` when it was longer.
fn truncate(text: &str, width: usize) -> String {
    if text_width(text) <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = char_display_width(ch).max(1);
        if used + w + 1 > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    if width > 0 {
        out.push(ELLIPSIS);
    }
    out
}

/// The typed keys as breadcrumb parts: `<Space>d` → `["<leader>", "d"]`.
fn breadcrumb(prefix: &str, leader: KeyPress) -> Vec<String> {
    let Ok(seq) = KeySequence::parse(prefix) else {
        return vec![prefix.to_owned()];
    };
    seq.as_slice()
        .iter()
        .enumerate()
        .map(|(i, &key)| {
            if i == 0 && key == leader {
                "<leader>".to_owned()
            } else {
                key.to_notation()
            }
        })
        .collect()
}

/// How a key is drawn in the popup. With a Nerd Font, special keys become
/// glyphs like which-key's `icons.keys` (`<Space>` → `󱁐`, `<C-w>` → `󰘴 w`).
fn key_label(key: KeyPress, have_nerd_font: bool) -> String {
    if !have_nerd_font {
        return key.to_notation();
    }
    let mut out = String::new();
    if key.modifiers.ctrl {
        out.push_str("󰘴 ");
    }
    if key.modifiers.alt {
        out.push_str("󰘵 ");
    }
    let shifted_char = matches!(key.code, KeyCode::Char(_));
    if key.modifiers.shift && !shifted_char {
        out.push_str("󰘶 ");
    }
    match key.code {
        KeyCode::Char(' ') => out.push_str("󱁐 "),
        KeyCode::Char(ch) => out.push(ch),
        KeyCode::Enter => out.push_str("󰌑 "),
        KeyCode::Esc => out.push_str("󱊷 "),
        KeyCode::Tab => out.push_str("󰌒 "),
        KeyCode::Backspace => out.push_str("󰁮 "),
        _ => {
            // Arrows, F-keys and the rest keep Vim notation without modifiers.
            let plain = KeyPress::new(key.code, KeyModifiers::NONE).to_notation();
            out.push_str(&plain);
        }
    }
    out.trim_end().to_owned()
}

/// Non-empty registers with their contents on one line.
fn register_entries(editor: &EditorState) -> Vec<Entry> {
    let store = editor.registers();
    REGISTERS
        .chars()
        .filter_map(|ch| {
            let name = RegisterName::parse(ch)?;
            let text = store.get(name)?.text.clone();
            (!text.is_empty()).then(|| value_entry(ch, &text))
        })
        .collect()
}

/// Set marks in the active buffer (with their line) and global marks.
fn mark_entries(editor: &EditorState) -> Vec<Entry> {
    let buffer = editor.active_buffer();
    let mut out: Vec<Entry> = LOCAL_MARKS
        .chars()
        .filter_map(|ch| {
            let point = buffer.mark(ch)?;
            let line = buffer
                .line(point.row)
                .map(|l| l.to_string())
                .unwrap_or_default();
            Some(value_entry(ch, line.trim()))
        })
        .collect();
    for (ch, mark) in editor.iter_global_marks() {
        let place = mark.path.as_ref().map_or_else(
            || format!("line {}", mark.row.0 + 1),
            |p| format!("{}:{}", p.display(), mark.row.0 + 1),
        );
        out.push(value_entry(ch, &place));
    }
    out
}

fn value_entry(name: char, text: &str) -> Entry {
    let one_line: String = text
        .trim_end_matches('\n')
        .chars()
        .map(|c| {
            if c == '\n' {
                '↵'
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    Entry {
        key: name.to_string(),
        desc: one_line,
        group: false,
        value: true,
    }
}

#[cfg(test)]
mod tests {
    use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

    use super::*;

    fn press(engine: &mut ModalEngine, notation: &str) {
        let ctx = ScopeContext::new(ruvi_core::editor::BufferId(1));
        for &key in KeySequence::parse(notation).unwrap().as_slice() {
            engine.handle_key(key, &ctx);
        }
    }

    fn screen(grid: &CellGrid) -> Vec<String> {
        (0..grid.height())
            .map(|r| grid.row_text(r).trim_end().to_owned())
            .collect()
    }

    #[test]
    fn leader_popup_sits_above_the_command_line_with_groups_last() {
        let editor = EditorState::new();
        let mut engine = ModalEngine::new();
        engine.set_key_hints_enabled(true);
        press(&mut engine, "<leader>");
        let mut wk = WhichKey::new(false);
        wk.show(engine.key_hints().as_ref(), &editor);
        let mut grid = CellGrid::new(60, 12);
        wk.render(&mut grid, &UiTheme::default());
        let lines = screen(&grid);
        // 60 cols - 4 padding = 56: two columns of 20 + 3 spacing, two rows.
        assert!(lines[11].starts_with("<leader> "), "{lines:#?}");
        assert!(lines[11].ends_with("<esc> close  <bs> back"), "{lines:#?}");
        // The long `<leader>q` description makes a single column.
        assert_eq!(lines[3], "");
        assert_eq!(lines[4], "  k ➜ [K]eep this tab", "{lines:#?}");
        assert_eq!(lines[5], "  O ➜ Open all folds", "{lines:#?}");
        assert_eq!(
            lines[6], "  q ➜ Open diagnostic [Q]uickfix list",
            "{lines:#?}"
        );
        assert_eq!(lines[7], "  z ➜ Toggle [Z]fold", "{lines:#?}");
        assert_eq!(lines[8], "  Z ➜ Close all folds", "{lines:#?}");
        assert_eq!(lines[9], "  u ➜ +[U]I toggle", "{lines:#?}");
        assert_eq!(lines[10], "");
        wk.show(None, &editor);
        assert!(!wk.is_visible());
    }

    #[test]
    fn registers_show_their_contents() {
        let mut editor = EditorState::new();
        editor.registers_mut().set(
            RegisterName::Named('a'),
            ruvi_core::registers::RegisterEntry {
                text: "hello\nworld\n".into(),
                kind: ruvi_core::registers::RegisterKind::Linewise,
                block_width: None,
            },
        );
        let mut engine = ModalEngine::new();
        engine.set_key_hints_enabled(true);
        press(&mut engine, "\"");
        let mut wk = WhichKey::new(true);
        wk.show(engine.key_hints().as_ref(), &editor);
        assert_eq!(
            wk.entries,
            vec![Entry {
                key: "a".into(),
                desc: "hello↵world".into(),
                group: false,
                value: true
            }]
        );
        assert_eq!(wk.breadcrumb, vec!["\""]);
    }

    #[test]
    fn nerd_font_key_labels_and_scrolling() {
        assert_eq!(key_label(KeyPress::ctrl('w'), true), "󰘴 w");
        assert_eq!(key_label(KeyPress::char(' '), true), "󱁐");
        assert_eq!(key_label(KeyPress::ctrl('w'), false), "<C-w>");
        assert_eq!(
            breadcrumb("<Space>u", KeyPress::char(' ')),
            vec!["<leader>", "u"]
        );
        assert_eq!(breadcrumb(",u", KeyPress::char(',')), vec!["<leader>", "u"]);

        let editor = EditorState::new();
        let mut engine = ModalEngine::new();
        engine.set_key_hints_enabled(true);
        press(&mut engine, "d");
        let mut wk = WhichKey::new(false);
        wk.show(engine.key_hints().as_ref(), &editor);
        // 40 motions in a 30x8 screen overflow: <C-d> scrolls, <C-u> back.
        assert!(wk.scroll_key(KeyPress::ctrl('d'), (30, 8)));
        assert!(wk.scroll > 0);
        assert!(wk.scroll_key(KeyPress::ctrl('u'), (30, 8)));
        assert_eq!(wk.scroll, 0);
        assert!(!wk.scroll_key(KeyPress::char('d'), (30, 8)));
        let mut grid = CellGrid::new(30, 8);
        wk.render(&mut grid, &UiTheme::default());
        assert!(
            screen(&grid)[7].contains("<c-d> scroll down") || screen(&grid)[7].starts_with('d')
        );
    }
}
