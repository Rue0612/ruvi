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
//! the text. The cursor stops only on the lines the view says are choices, and
//! a left click on one takes it. In a view with a field ([`field`]), the field
//! has the keys first. The line a view lets the user copy is in [`copy`].

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use ruvi_modal::{KeyCode, KeyPress, KeySequence};
use ruvi_protocols::plugin::{
    UiFieldSubmitParams, UiKeyParams, UiResizedParams, View, ViewId, ViewKind,
};
use ruvi_tui::ui::{CellGrid, MouseButton, MouseEvent, MouseKind, UiTheme};

use super::confirm::asker;
use super::views_draw::{Layout, RowIndex, Shown, details, draw_too_small, draw_view, row_index};
use crate::config::PluginHostConfig;
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin in the [`crate::plugin::PluginHost`].
pub const PLUGIN_NAME: &str = "plugin_views";
/// Most views one plugin may have open at once.
pub const MAX_VIEWS_PER_PLUGIN: usize = 8;
/// Most lines a view may have (a longer one is refused, not cut).
pub const MAX_VIEW_LINES: usize = 10_000;
/// Smallest window drawn; on a smaller screen a compact close notice is shown.
const MIN_COLS: u16 = 20;
/// Smallest window height drawn, in rows.
const MIN_ROWS: u16 = 5;
/// Rows under the windows: the statusline and the command line.
pub(super) const RESERVED_BOTTOM_ROWS: u16 = 2;
/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: isize = 3;
/// Percent of the whole screen.
const FULL: u8 = 100;
/// Separator between legend entries.
pub(super) const LEGEND_GAP: &str = "   ";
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
    /// Says that it is from `owner`, on the window itself.
    asker: String,
    view: View,
    /// The keys of `view.keys`, parsed: `(key, index into view.keys)`.
    keys: Vec<(KeyPress, usize)>,
    cursor: usize,
    /// The text of `view.field`.
    field: Option<Field>,
    /// The line of `view.copy` was just copied, and shows as selected.
    copied: bool,
    scroll: usize,
    /// How `view.lines` wrap, filled when first needed.
    wrapped: RefCell<Option<RowIndex>>,
    /// How much of its cards was on the screen.
    reading: RefCell<Reading>,
    /// The room the plugin was last told, as `(cols, rows)`.
    told: Option<(u16, u16)>,
}

impl OpenView {
    /// What of it is drawn.
    fn shown(&self) -> Shown<'_> {
        Shown {
            view: &self.view,
            asker: &self.asker,
            field: self.field.as_ref(),
            cursor: self.cursor,
            copied: self.copied,
            scroll: self.scroll,
        }
    }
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
    /// What the user asked to copy, or why it can't be.
    to_copy: Option<HostRequest>,
    /// How long a card must be on the screen before a key answers it
    /// (`question_delay`).
    delay: Duration,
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
            to_copy: None,
            // Nothing is answered before the delay is known.
            delay: Duration::MAX,
        }
    }

    /// Checks a view and parses its keys.
    fn prepare(view: &View) -> Result<Vec<(KeyPress, usize)>, String> {
        if view.kind == ViewKind::Home {
            return Err("a home view is opened with ui/open, never turned into one".to_owned());
        }
        let lines = view.lines.len() + details::lines_of(view);
        if lines > MAX_VIEW_LINES {
            return Err(format!(
                "a view may have at most {MAX_VIEW_LINES} lines, this one has {lines}"
            ));
        }
        for (name, percent) in [("width", view.width), ("height", view.height)] {
            if percent.is_some_and(|p| p == 0 || p > FULL) {
                return Err(format!("`{name}` is a percentage from 1 to {FULL}"));
            }
        }
        field::check(view)?;
        copy::check(view)?;
        cards::check(view)?;
        details::check(view)?;
        let mut keys = Vec::with_capacity(view.keys.len());
        for (index, key) in view.keys.iter().enumerate() {
            let press = match KeySequence::parse(&key.key) {
                Ok(KeySequence(presses)) if presses.len() == 1 => presses[0],
                _ => return Err(format!("`{}` is not a single key", key.key)),
            };
            if view.field.is_some() && field::is_move_key(press) {
                return Err(format!("the view's field already uses `{}`", key.key));
            }
            if view.copy.is_some() && copy::is_copy_key(press) {
                return Err(format!("the view's copy already uses `{}`", key.key));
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
            asker: asker(owner),
            cursor: line_in(&view, 0),
            field: view.field.as_ref().map(|_| Field::default()),
            view,
            keys,
            copied: false,
            scroll: 0,
            wrapped: RefCell::default(),
            reading: RefCell::default(),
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
    /// when it still exists, unless the view names another. A text stays
    /// scrolled where it was, unless it is another one.
    ///
    /// # Errors
    /// A message for the plugin when the view is not open (or not its own)
    /// or the new content is invalid.
    pub fn update(&mut self, owner: &str, id: ViewId, view: View) -> Result<(), String> {
        let keys = Self::prepare(&view)?;
        let open = self.find(owner, id)?;
        let was = open.cursor;
        open.cursor = line_in(&view, cards::followed(&open.view, was, &view));
        let read = open.reading.take();
        let read = read.carried((&open.view, was), (&view, open.cursor));
        open.reading = RefCell::new(read);
        open.field = field::updated(open.field.take(), &open.view, &view);
        open.copied &= copy::text(&open.view) == copy::text(&view);
        if view.lines.is_empty() || is_another_text(&open.view, &view) {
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

    /// Whether `key` is the `:` of the editor: not one the plugin has given
    /// to the view, nor a character for a field.
    fn opens_command_line(&self, key: KeyPress) -> bool {
        key == KeyPress::char(':')
            && self.views.last().is_some_and(|top| {
                top.view.field.is_none() && !top.keys.iter().any(|(press, _)| *press == key)
            })
    }

    /// Handles a key for the topmost view.
    pub(crate) fn handle_key_inner(&mut self, key: KeyPress, term: (u16, u16)) {
        self.key_at(key, term, Instant::now());
    }

    /// The same, for a key pressed at `now`.
    fn key_at(&mut self, key: KeyPress, term: (u16, u16), now: Instant) {
        let key = key.normalized();
        // What is typed never goes into a field that isn't on the screen.
        if self.is_drawn(Some(term)) && self.field_key(key) {
            return;
        }
        if self.copy_key(key, term) {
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
            self.press(index, term, now);
            return;
        }
        let rows = self.layout_of(top, term).map_or(1, |l| l.rows());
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

    fn release_keys(&mut self) -> bool {
        // A window with a field asks for something: only `q` or `<Esc>` closes it.
        let asks = self.views.iter().any(|open| open.view.field.is_some());
        while !asks && self.has_open() {
            self.close_top();
        }
        !asks
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        if self.opens_command_line(key) {
            cx.request(HostRequest::CommandLine(String::new()));
            return;
        }
        self.handle_key_inner(key, cx.term_size);
        self.request_copy(cx);
    }

    fn handle_paste(&mut self, text: &str) -> bool {
        self.field_paste(text)
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_by(WHEEL_ROWS, cx.term_size),
            MouseKind::ScrollUp => self.move_by(-WHEEL_ROWS, cx.term_size),
            MouseKind::Down(MouseButton::Left) => {
                let taken = self.click(mouse, cx.term_size);
                self.request_copy(cx);
                return taken;
            }
            _ => return false,
        }
        true
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let (cols, rows) = (grid.width(), grid.height());
        for open in &self.views {
            // Only the view on top, with the keyboard, may show a cursor.
            grid.set_cursor(None, grid.cursor_shape());
            let theme = &theme.for_plugin(&open.owner);
            let Some(layout) = self.layout_of(open, (cols, rows)) else {
                draw_too_small(&open.view, grid, theme);
                continue;
            };
            let mut wrapped = open.wrapped.borrow_mut();
            let index = row_index(&mut wrapped, &open.view, layout.cols());
            draw_view(open.shown(), index, &layout, grid, theme);
        }
    }
}

#[path = "views_cursor.rs"]
mod cursor;
pub(super) use cursor::can_stop;
use cursor::{is_another_text, line_in};

#[path = "views_cards.rs"]
pub(super) mod cards;
#[path = "views_copy.rs"]
pub(super) mod copy;
#[path = "views_reading.rs"]
mod reading;
use reading::Reading;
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
