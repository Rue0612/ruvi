//! Windows and panels that external plugins open with `ui/open`.
//!
//! The plugin sends *what* to show ([`View`]: styled lines, a title, keys);
//! this module decides *how*: size, placement, scrolling, the cursor line, the
//! key legend and the colors, all from the active theme. The plugin never
//! picks a color and never sees a key except the ones it declared.
//!
//! Nothing here runs a plugin or reads the disk. The module is created on the
//! first `ui/open` and costs nothing before that. Keys pressed in a view are
//! queued as [`Outgoing`] messages; the event loop sends them to the plugin
//! (`ui/key`, `ui/closed`) so a slow plugin never blocks typing.
//!
//! Keys while a view is open (the topmost view has the keyboard):
//! `q`/`<Esc>` close it, then the keys the plugin declared, then `j`/`k`,
//! `<Down>`/`<Up>`, `<C-n>`/`<C-p>`, `<C-d>`/`<C-u>`, `<PageDown>`/`<PageUp>`,
//! `g`/`G` and the mouse wheel move the cursor line (a `list` view) or scroll
//! the text.

use std::collections::BTreeSet;

use ruvi_modal::{KeyCode, KeyPress, KeySequence};
use ruvi_protocols::plugin::{Span, Style, UiKeyParams, View, ViewId, ViewKind};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, MouseEvent, MouseKind, UiTheme, draw_rounded_box,
};

use crate::config::PluginsConfig;
use crate::features::file_tree::write_sanitized_graphemes;
use crate::plugin::{LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin in the [`crate::plugin::PluginHost`].
pub const PLUGIN_NAME: &str = "plugin_views";
/// Most views one plugin may have open at once.
pub const MAX_VIEWS_PER_PLUGIN: usize = 8;
/// Most lines a view may have (a longer one is refused, not cut).
pub const MAX_VIEW_LINES: usize = 10_000;
/// Smallest window drawn; on a smaller screen views are hidden.
const MIN_COLS: u16 = 20;
/// Smallest window height drawn, in rows, with its border.
const MIN_ROWS: u16 = 5;
/// Rows under the windows: the statusline and the command line.
const RESERVED_BOTTOM_ROWS: u16 = 2;
/// Blank columns between the border and the text.
const TEXT_PADDING: usize = 1;
/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: isize = 3;
/// Percent of the whole screen.
const FULL: u8 = 100;
/// Separator between legend entries.
const LEGEND_GAP: &str = "  ";
/// Legend entry Ruvi adds itself.
const CLOSE_KEY: &str = "q";
/// Text of the legend entry Ruvi adds itself.
const CLOSE_DESC: &str = "close";

/// Default sizes of views that do not choose one (`[plugins] view_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewSizes {
    /// Float width, percent of the screen.
    pub float_width: u8,
    /// Float height, percent of the screen.
    pub float_height: u8,
    /// Right panel width, percent of the screen.
    pub panel_width: u8,
    /// Bottom panel height, percent of the screen.
    pub panel_height: u8,
}

impl From<&PluginsConfig> for ViewSizes {
    fn from(config: &PluginsConfig) -> Self {
        Self {
            float_width: config.view_float_width,
            float_height: config.view_float_height,
            panel_width: config.view_panel_width,
            panel_height: config.view_panel_height,
        }
    }
}

/// A message for a plugin, produced by a key the user pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outgoing {
    /// `ui/key`.
    Key {
        /// Plugin that owns the view.
        plugin: String,
        /// Body of the notification.
        params: UiKeyParams,
    },
    /// `ui/closed`: the user closed the view.
    Closed {
        /// Plugin that owns the view.
        plugin: String,
        /// The view.
        view: ViewId,
    },
}

/// Lifecycle spec: created on the first `ui/open`.
#[must_use]
pub fn plugin_spec(sizes: ViewSizes) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: None,
        factory: Box::new(move || Box::new(PluginViews::new(sizes))),
    }
}

struct OpenView {
    id: ViewId,
    owner: String,
    view: View,
    /// The keys of `view.keys`, parsed: `(key, index into view.keys)`.
    keys: Vec<(KeyPress, usize)>,
    cursor: usize,
    scroll: usize,
}

/// Where a view is drawn, in screen cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    top: u16,
    left: u16,
    width: u16,
    height: u16,
}

impl Rect {
    /// Rows of text between the border and the legend row.
    fn content_rows(self) -> usize {
        usize::from(self.height.saturating_sub(2)).saturating_sub(1)
    }
}

/// The open views of all plugins.
pub struct PluginViews {
    sizes: ViewSizes,
    /// Bottom to top; the last one has the keyboard.
    views: Vec<OpenView>,
    next_id: u64,
    outbox: Vec<Outgoing>,
}

/// `part` percent of `total`, at least `min` and at most `total`.
fn percent_of(total: u16, part: u8, min: u16) -> u16 {
    let value = u32::from(total) * u32::from(part.clamp(1, FULL)) / u32::from(FULL);
    u16::try_from(value).unwrap_or(total).max(min).min(total)
}

impl PluginViews {
    /// Creates the view host.
    #[must_use]
    pub const fn new(sizes: ViewSizes) -> Self {
        Self {
            sizes,
            views: Vec::new(),
            next_id: 1,
            outbox: Vec::new(),
        }
    }

    /// Checks a view and parses its keys.
    fn prepare(view: &View) -> Result<Vec<(KeyPress, usize)>, String> {
        if view.lines.len() > MAX_VIEW_LINES {
            return Err(format!(
                "a view may have at most {MAX_VIEW_LINES} lines, this one has {}",
                view.lines.len()
            ));
        }
        for (name, percent) in [("width", view.width), ("height", view.height)] {
            if percent.is_some_and(|p| p == 0 || p > FULL) {
                return Err(format!("`{name}` is a percentage from 1 to {FULL}"));
            }
        }
        let mut keys = Vec::with_capacity(view.keys.len());
        for (index, key) in view.keys.iter().enumerate() {
            let press = match KeySequence::parse(&key.key) {
                Ok(KeySequence(presses)) if presses.len() == 1 => presses[0],
                _ => return Err(format!("`{}` is not a single key", key.key)),
            };
            keys.push((press, index));
        }
        Ok(keys)
    }

    /// Opens a view for `owner` on top of the others.
    ///
    /// # Errors
    /// A message for the plugin when the view is invalid or the plugin has
    /// too many views open.
    pub fn open(&mut self, owner: &str, view: View) -> Result<ViewId, String> {
        let keys = Self::prepare(&view)?;
        if self.views.iter().filter(|v| v.owner == owner).count() >= MAX_VIEWS_PER_PLUGIN {
            return Err(format!(
                "at most {MAX_VIEWS_PER_PLUGIN} views may be open at once; close one first"
            ));
        }
        let id = ViewId(self.next_id);
        self.next_id += 1;
        self.views.push(OpenView {
            id,
            owner: owner.to_owned(),
            view,
            keys,
            cursor: 0,
            scroll: 0,
        });
        Ok(id)
    }

    fn index_of(&self, owner: &str, id: ViewId) -> Result<usize, String> {
        self.views
            .iter()
            .position(|v| v.id == id && v.owner == owner)
            .ok_or_else(|| format!("view {} is not open", id.0))
    }

    /// Replaces the content of a view. The cursor line stays where it was
    /// when it still exists.
    ///
    /// # Errors
    /// A message for the plugin when the view is not open (or not its own)
    /// or the new content is invalid.
    pub fn update(&mut self, owner: &str, id: ViewId, view: View) -> Result<(), String> {
        let index = self.index_of(owner, id)?;
        let keys = Self::prepare(&view)?;
        let open = &mut self.views[index];
        open.cursor = open.cursor.min(view.lines.len().saturating_sub(1));
        open.scroll = open.scroll.min(view.lines.len().saturating_sub(1));
        open.view = view;
        open.keys = keys;
        Ok(())
    }

    /// Closes a view the plugin opened.
    ///
    /// # Errors
    /// A message for the plugin when the view is not open (or not its own).
    pub fn close(&mut self, owner: &str, id: ViewId) -> Result<(), String> {
        let index = self.index_of(owner, id)?;
        self.views.remove(index);
        Ok(())
    }

    /// Closes every view of a plugin that is no longer running.
    pub fn close_all_of(&mut self, owner: &str) {
        self.views.retain(|v| v.owner != owner);
    }

    /// Whether any view is open.
    #[must_use]
    pub fn has_open(&self) -> bool {
        !self.views.is_empty()
    }

    /// The plugins that have views open.
    #[must_use]
    pub fn owners(&self) -> BTreeSet<&str> {
        self.views.iter().map(|v| v.owner.as_str()).collect()
    }

    /// The messages the plugins are waiting for, oldest first.
    pub fn take_outgoing(&mut self) -> Vec<Outgoing> {
        std::mem::take(&mut self.outbox)
    }

    /// Where `view` is drawn on a screen of `cols` x `rows`, or `None` when
    /// the screen is too small.
    fn rect_of(&self, view: &View, cols: u16, rows: u16) -> Option<Rect> {
        let usable = rows.saturating_sub(RESERVED_BOTTOM_ROWS);
        if cols < MIN_COLS || usable < MIN_ROWS {
            return None;
        }
        let rect = match view.kind {
            ViewKind::Float => {
                let width =
                    percent_of(cols, view.width.unwrap_or(self.sizes.float_width), MIN_COLS);
                let height = percent_of(
                    usable,
                    view.height.unwrap_or(self.sizes.float_height),
                    MIN_ROWS,
                );
                Rect {
                    top: (usable - height) / 2,
                    left: (cols - width) / 2,
                    width,
                    height,
                }
            }
            ViewKind::PanelRight => {
                let width =
                    percent_of(cols, view.width.unwrap_or(self.sizes.panel_width), MIN_COLS);
                let height = percent_of(usable, view.height.unwrap_or(FULL), MIN_ROWS);
                Rect {
                    top: 0,
                    left: cols - width,
                    width,
                    height,
                }
            }
            ViewKind::PanelBottom => {
                let width = percent_of(cols, view.width.unwrap_or(FULL), MIN_COLS);
                let height = percent_of(
                    usable,
                    view.height.unwrap_or(self.sizes.panel_height),
                    MIN_ROWS,
                );
                Rect {
                    top: usable - height,
                    left: cols - width,
                    width,
                    height,
                }
            }
        };
        Some(rect)
    }

    fn close_top(&mut self) {
        if let Some(open) = self.views.pop() {
            self.outbox.push(Outgoing::Closed {
                plugin: open.owner,
                view: open.id,
            });
        }
    }

    /// Moves the cursor line (a `list` view) or the text, keeping the cursor
    /// on screen.
    fn move_by(&mut self, delta: isize, term: (u16, u16)) {
        let rect = self
            .views
            .last()
            .and_then(|v| self.rect_of(&v.view, term.0, term.1));
        let rows = rect.map_or(1, Rect::content_rows).max(1);
        let Some(open) = self.views.last_mut() else {
            return;
        };
        let last = open.view.lines.len().saturating_sub(1);
        if open.view.list {
            open.cursor = open.cursor.saturating_add_signed(delta).min(last);
            open.scroll = scroll_for(open.scroll, open.cursor, open.view.lines.len(), rows);
        } else {
            let max_scroll = open.view.lines.len().saturating_sub(rows);
            open.scroll = open.scroll.saturating_add_signed(delta).min(max_scroll);
        }
    }

    /// Handles a key for the topmost view.
    pub(crate) fn handle_key_inner(&mut self, key: KeyPress, term: (u16, u16)) {
        let key = key.normalized();
        let Some(top) = self.views.last() else {
            return;
        };
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        if key.code == KeyCode::Esc || (plain && key.code == KeyCode::Char('q')) {
            self.close_top();
            return;
        }
        if let Some(&(_, index)) = top.keys.iter().find(|(press, _)| *press == key) {
            let params = UiKeyParams {
                view: top.id,
                action: top.view.keys[index].action.clone(),
                line: top.view.list.then_some(top.cursor),
            };
            self.outbox.push(Outgoing::Key {
                plugin: top.owner.clone(),
                params,
            });
            return;
        }
        let rows = self
            .rect_of(&top.view, term.0, term.1)
            .map_or(1, Rect::content_rows);
        let half = isize::try_from(rows / 2).unwrap_or(1).max(1);
        let page = isize::try_from(rows).unwrap_or(1).max(1);
        match (key.code, key.modifiers.ctrl, plain) {
            (KeyCode::Down, ..) | (KeyCode::Char('n'), true, _) | (KeyCode::Char('j'), _, true) => {
                self.move_by(1, term);
            }
            (KeyCode::Up, ..) | (KeyCode::Char('p'), true, _) | (KeyCode::Char('k'), _, true) => {
                self.move_by(-1, term);
            }
            (KeyCode::Char('d'), true, _) => self.move_by(half, term),
            (KeyCode::Char('u'), true, _) => self.move_by(-half, term),
            (KeyCode::PageDown, ..) => self.move_by(page, term),
            (KeyCode::PageUp, ..) => self.move_by(-page, term),
            (KeyCode::Home, ..) | (KeyCode::Char('g'), _, true) => {
                self.move_by(isize::MIN / 2, term);
            }
            (KeyCode::End, ..) | (KeyCode::Char('G'), _, true) => {
                self.move_by(isize::MAX / 2, term);
            }
            _ => {}
        }
    }

    /// Draws one view.
    fn draw(open: &OpenView, rect: Rect, grid: &mut CellGrid, theme: &UiTheme) {
        let view = &open.view;
        draw_rounded_box(
            grid,
            rect.top,
            rect.left,
            rect.width,
            rect.height,
            view.title.as_deref(),
            theme.float_border_fg,
            theme.float_bg,
        );
        let inner_cols = usize::from(rect.width.saturating_sub(2));
        let base_col = rect.left + 1;
        let rows = rect.content_rows();
        let scroll = if view.list {
            scroll_for(open.scroll, open.cursor, view.lines.len(), rows)
        } else {
            open.scroll
        };
        for (visible, line) in view.lines.iter().skip(scroll).take(rows).enumerate() {
            let row = rect.top + 1 + u16::try_from(visible).unwrap_or(0);
            let bg = if view.list && scroll + visible == open.cursor {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            fill_row(grid, row, base_col, inner_cols, bg, theme);
            let mut off = TEXT_PADDING;
            for span in line {
                off = put_span(grid, row, base_col, off, inner_cols, span, bg, theme);
            }
        }
        // Legend on the last inner row: the plugin's keys, then `q close`.
        let legend_row = rect.top + rect.height - 2;
        fill_row(
            grid,
            legend_row,
            base_col,
            inner_cols,
            theme.float_bg,
            theme,
        );
        let mut off = TEXT_PADDING;
        let entries = view
            .keys
            .iter()
            .map(|k| (k.key.as_str(), k.desc.as_str()))
            .chain(std::iter::once((CLOSE_KEY, CLOSE_DESC)));
        for (key, desc) in entries {
            let key_fg = style_color(Style::Key, theme);
            off = write_sanitized_graphemes(
                grid,
                legend_row,
                base_col,
                off,
                inner_cols,
                key,
                key_fg,
                theme.float_bg,
                CellModifiers::BOLD,
            );
            let text = format!(" {desc}{LEGEND_GAP}");
            off = write_sanitized_graphemes(
                grid,
                legend_row,
                base_col,
                off,
                inner_cols,
                &text,
                style_color(Style::Muted, theme),
                theme.float_bg,
                CellModifiers::NONE,
            );
            if off >= inner_cols {
                break;
            }
        }
    }
}

/// The scroll offset that keeps `cursor` in a window of `rows` lines.
const fn scroll_for(stored: usize, cursor: usize, total: usize, rows: usize) -> usize {
    if rows == 0 || total <= rows {
        return 0;
    }
    let mut scroll = if stored > total - rows {
        total - rows
    } else {
        stored
    };
    if cursor < scroll {
        scroll = cursor;
    } else if cursor >= scroll + rows {
        scroll = cursor + 1 - rows;
    }
    scroll
}

/// The theme color of a text style.
const fn style_color(style: Style, theme: &UiTheme) -> Color {
    match style {
        Style::Normal => theme.float_fg,
        Style::Title => theme.float_title_fg,
        Style::Muted => theme.plugin_muted_fg,
        Style::Accent => theme.plugin_accent_fg,
        Style::Key => theme.plugin_key_fg,
        Style::Ok => theme.plugin_ok_fg,
        Style::Warn => theme.plugin_warn_fg,
        Style::Error => theme.plugin_error_fg,
        Style::Info => theme.plugin_info_fg,
    }
}

fn fill_row(grid: &mut CellGrid, row: u16, base_col: u16, cols: usize, bg: Color, theme: &UiTheme) {
    for off in 0..cols {
        let col = base_col.saturating_add(u16::try_from(off).unwrap_or(0));
        grid.set_cell_with_char(row, col, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
    }
}

#[allow(clippy::too_many_arguments)]
fn put_span(
    grid: &mut CellGrid,
    row: u16,
    base_col: u16,
    off: usize,
    max_cols: usize,
    span: &Span,
    bg: Color,
    theme: &UiTheme,
) -> usize {
    let modifiers = if span.style == Style::Title {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    };
    write_sanitized_graphemes(
        grid,
        row,
        base_col,
        off,
        max_cols,
        &span.text,
        style_color(span.style, theme),
        bg,
        modifiers,
    )
}

impl Plugin for PluginViews {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn has_focus(&self) -> bool {
        !self.views.is_empty()
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        self.handle_key_inner(key, cx.term_size);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_by(WHEEL_ROWS, cx.term_size),
            MouseKind::ScrollUp => self.move_by(-WHEEL_ROWS, cx.term_size),
            _ => return false,
        }
        true
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let (cols, rows) = (grid.width(), grid.height());
        for open in &self.views {
            if let Some(rect) = self.rect_of(&open.view, cols, rows) {
                Self::draw(open, rect, grid, theme);
            }
        }
    }
}

#[cfg(test)]
#[path = "views_unit_tests.rs"]
mod tests;
