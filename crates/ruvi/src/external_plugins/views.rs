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
//! the text. In a view with a field ([`field`]), the field has them first.

use std::cell::RefCell;
use std::collections::BTreeSet;

use ruvi_modal::{KeyCode, KeyPress, KeySequence};
use ruvi_protocols::plugin::{
    UiFieldSubmitParams, UiKeyParams, UiResizedParams, View, ViewId, ViewKind,
};
use ruvi_tui::ui::{CellGrid, MouseEvent, MouseKind, UiTheme};

use super::views_draw::{
    RowIndex, Shown, content_rows, draw_too_small, draw_view, row_index, scroll_for_span,
    text_width,
};
use crate::config::PluginHostConfig;
use crate::plugin::{LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin in the [`crate::plugin::PluginHost`].
pub const PLUGIN_NAME: &str = "plugin_views";
/// Most views one plugin may have open at once.
pub const MAX_VIEWS_PER_PLUGIN: usize = 8;
/// Most lines a view may have (a longer one is refused, not cut).
pub const MAX_VIEW_LINES: usize = 10_000;
/// Smallest window drawn; on a smaller screen a compact close notice is shown.
const MIN_COLS: u16 = 20;
/// Smallest window height drawn, in rows, with its border.
const MIN_ROWS: u16 = 5;
/// Rows under the windows: the statusline and the command line.
pub(super) const RESERVED_BOTTOM_ROWS: u16 = 2;
/// Blank columns between the border and the text.
pub(super) const TEXT_PADDING: usize = 1;
/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: isize = 3;
/// Percent of the whole screen.
const FULL: u8 = 100;
/// Separator between legend entries.
pub(super) const LEGEND_GAP: &str = "  ";
/// Legend entry Ruvi adds itself.
pub(super) const CLOSE_KEY: &str = "q";
/// Text of the legend entry Ruvi adds itself.
pub(super) const CLOSE_DESC: &str = "close";

/// Default sizes of views that do not choose one (`[plugin_host] view_*`).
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

impl From<&PluginHostConfig> for ViewSizes {
    fn from(config: &PluginHostConfig) -> Self {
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
    /// `ui/field/submit`.
    Field {
        /// Plugin that owns the view.
        plugin: String,
        /// Body of the notification.
        params: UiFieldSubmitParams,
    },
    /// `ui/closed`: the user closed the view.
    Closed {
        /// Plugin that owns the view.
        plugin: String,
        /// The view.
        view: ViewId,
    },
    /// `ui/resized` for `plugin`.
    Resized {
        plugin: String,
        params: UiResizedParams,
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
    /// The text of `view.field`.
    field: Option<Field>,
    scroll: usize,
    /// How `view.lines` wrap, filled when first needed.
    wrapped: RefCell<Option<RowIndex>>,
    /// The room the plugin was last told, as `(cols, rows)`.
    told: Option<(u16, u16)>,
}

/// Where a view is drawn, in screen cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub(super) top: u16,
    pub(super) left: u16,
    pub(super) width: u16,
    pub(super) height: u16,
}

/// The open views of all plugins.
pub struct PluginViews {
    sizes: ViewSizes,
    /// Bottom to top; the last one has the keyboard.
    views: Vec<OpenView>,
    /// Views with a field that the user hasn't seen yet ([`waiting`]).
    waiting: Vec<OpenView>,
    next_id: u64,
    /// The terminal's size, once known.
    screen: Option<(u16, u16)>,
    outbox: Vec<Outgoing>,
}

/// The cursor line that `view` asks for, or else `now`, among its lines.
fn line_in(view: &View, now: usize) -> usize {
    let last = view.lines.len().saturating_sub(1);
    let first = field::first_choice(view).unwrap_or(0);
    view.cursor.unwrap_or(now).min(last).max(first)
}

impl PluginViews {
    /// Creates the view host.
    #[must_use]
    pub const fn new(sizes: ViewSizes) -> Self {
        Self {
            sizes,
            views: Vec::new(),
            waiting: Vec::new(),
            next_id: 1,
            screen: None,
            outbox: Vec::new(),
        }
    }

    /// Checks a view and parses its keys.
    fn prepare(view: &View) -> Result<Vec<(KeyPress, usize)>, String> {
        if view.kind == ViewKind::Home {
            return Err("a home view is opened with ui/open, never turned into one".to_owned());
        }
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
        field::check(view)?;
        let mut keys = Vec::with_capacity(view.keys.len());
        for (index, key) in view.keys.iter().enumerate() {
            let press = match KeySequence::parse(&key.key) {
                Ok(KeySequence(presses)) if presses.len() == 1 => presses[0],
                _ => return Err(format!("`{}` is not a single key", key.key)),
            };
            if view.field.is_some() && field::is_move_key(press) {
                return Err(format!("the view's field already uses `{}`", key.key));
            }
            keys.push((press, index));
        }
        Ok(keys)
    }

    /// Opens a view for `owner` on top of the others, or under the field of
    /// another plugin that has the keyboard.
    ///
    /// # Errors
    /// A message for the plugin when the view is invalid or the plugin has
    /// too many views open.
    pub fn open(&mut self, owner: &str, view: View) -> Result<ViewId, String> {
        let keys = Self::prepare(&view)?;
        let all = self.views.iter().chain(&self.waiting);
        if all.filter(|v| v.owner == owner).count() >= MAX_VIEWS_PER_PLUGIN {
            return Err(format!(
                "at most {MAX_VIEWS_PER_PLUGIN} views may be open at once; close one first"
            ));
        }
        let id = ViewId(self.next_id);
        self.next_id += 1;
        let open = OpenView {
            id,
            owner: owner.to_owned(),
            cursor: line_in(&view, 0),
            field: view.field.as_ref().map(|_| Field::default()),
            view,
            keys,
            scroll: 0,
            wrapped: RefCell::default(),
            told: None,
        };
        self.views.insert(self.place_for(owner), open);
        Ok(id)
    }

    fn find(&mut self, owner: &str, id: ViewId) -> Result<&mut OpenView, String> {
        let all = self.views.iter_mut().chain(&mut self.waiting);
        all.into_iter()
            .find(|v| v.id == id && v.owner == owner)
            .ok_or_else(|| format!("view {} is not open", id.0))
    }

    /// Replaces the content of a view. The cursor line stays where it was
    /// when it still exists, unless the view names another.
    ///
    /// # Errors
    /// A message for the plugin when the view is not open (or not its own)
    /// or the new content is invalid.
    pub fn update(&mut self, owner: &str, id: ViewId, view: View) -> Result<(), String> {
        let keys = Self::prepare(&view)?;
        let open = self.find(owner, id)?;
        open.cursor = line_in(&view, open.cursor);
        open.field = field::updated(open.field.take(), &open.view, &view);
        if view.lines.is_empty() {
            open.scroll = 0;
        }
        open.view = view;
        open.wrapped = RefCell::default();
        open.keys = keys;
        Ok(())
    }

    /// Closes a view the plugin opened.
    ///
    /// # Errors
    /// A message for the plugin when the view is not open (or not its own).
    pub fn close(&mut self, owner: &str, id: ViewId) -> Result<(), String> {
        self.find(owner, id)?;
        self.views.retain(|v| v.id != id);
        self.waiting.retain(|v| v.id != id);
        Ok(())
    }

    /// Closes every view of a plugin that is no longer running.
    pub fn close_all_of(&mut self, owner: &str) {
        self.views.retain(|v| v.owner != owner);
        self.waiting.retain(|v| v.owner != owner);
    }

    /// Whether any view is open.
    #[must_use]
    pub fn has_open(&self) -> bool {
        !self.views.is_empty()
    }

    /// The plugin whose view has the keyboard.
    #[must_use]
    pub fn front_owner(&self) -> Option<&str> {
        self.views.last().map(|v| v.owner.as_str())
    }

    /// The plugins that have views open.
    #[must_use]
    pub fn owners(&self) -> BTreeSet<&str> {
        let all = self.views.iter().chain(&self.waiting);
        all.map(|v| v.owner.as_str()).collect()
    }

    /// The messages the plugins are waiting for, oldest first.
    pub fn take_outgoing(&mut self) -> Vec<Outgoing> {
        std::mem::take(&mut self.outbox)
    }

    fn close_top(&mut self) {
        if let Some(open) = self.views.pop() {
            self.outbox.push(Outgoing::Closed {
                plugin: open.owner,
                view: open.id,
            });
        }
    }

    /// Moves the cursor line (a `list` view) or scrolls wrapped display rows,
    /// keeping the selected item's wrapped rows on screen.
    fn move_by(&mut self, delta: isize, term: (u16, u16)) {
        let rect = self
            .views
            .last()
            .and_then(|v| self.rect_of(&v.view, term.0, term.1));
        let Some(open) = self.views.last_mut() else {
            return;
        };
        let rows = rect.map_or(1, |r| content_rows(&open.view, r));
        let inner_cols = rect.map_or(usize::from(MIN_COLS - 2), |r| {
            usize::from(r.width.saturating_sub(2))
        });
        let first = field::first_choice(&open.view).unwrap_or(0);
        let last = open.view.lines.len().saturating_sub(1);
        if open.view.list {
            open.cursor = open.cursor.saturating_add_signed(delta).min(last);
            open.cursor = open.cursor.max(first);
            let cache = open.wrapped.get_mut();
            let index = row_index(cache, &open.view, inner_cols);
            let (item_start, item_height) = index.span(open.cursor);
            let total_rows = index.total();
            open.scroll = scroll_for_span(open.scroll, item_start, item_height, total_rows, rows);
        } else {
            let cache = open.wrapped.get_mut();
            let total_rows = row_index(cache, &open.view, inner_cols).total();
            let max_scroll = total_rows.saturating_sub(rows);
            open.scroll = open.scroll.saturating_add_signed(delta).min(max_scroll);
        }
    }

    /// Handles a key for the topmost view.
    pub(crate) fn handle_key_inner(&mut self, key: KeyPress, term: (u16, u16)) {
        let key = key.normalized();
        // What is typed never goes into a field that isn't on the screen.
        if self.is_drawn(Some(term)) && self.field_key(key) {
            return;
        }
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
            .map_or(1, |r| content_rows(&top.view, r));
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

    fn handle_paste(&mut self, text: &str) -> bool {
        self.field_paste(text)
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
            // Only the view on top, with the keyboard, may show a cursor.
            grid.set_cursor(None, grid.cursor_shape());
            let plugin_theme = theme.for_plugin(&open.owner);
            if let Some(rect) = self.rect_of(&open.view, cols, rows) {
                draw_view(
                    Shown {
                        view: &open.view,
                        field: open.field.as_ref(),
                        cursor: open.cursor,
                        scroll: open.scroll,
                    },
                    &mut open.wrapped.borrow_mut(),
                    rect,
                    grid,
                    &plugin_theme,
                );
            } else {
                draw_too_small(open.view.title.as_deref(), grid, &plugin_theme);
            }
        }
    }
}

#[path = "views_field.rs"]
pub(super) mod field;
use field::Field;
#[path = "views_size.rs"]
mod size;
#[path = "views_waiting.rs"]
mod waiting;

#[cfg(test)]
#[path = "views_unit_tests.rs"]
mod tests;
