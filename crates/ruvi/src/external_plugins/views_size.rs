//! Where a view is drawn, and how much room their views have (`ui/open`, `ui/resized`),
//! so that they can lay their lines out for it.

use ruvi_core::layout::Rect;

use super::{
    FULL, Layout, MIN_COLS, MIN_ROWS, OpenView, Outgoing, PluginViews, RESERVED_BOTTOM_ROWS,
    UiResizedParams, View, ViewId, ViewKind, row_index,
};

/// `part` percent of `total`, at least `min` and at most `total`.
fn percent_of(total: u16, part: u8, min: u16) -> u16 {
    let value = u32::from(total) * u32::from(part.clamp(1, FULL)) / u32::from(FULL);
    u16::try_from(value).unwrap_or(total).max(min).min(total)
}

impl OpenView {
    /// The parts of the window when it takes all of `area`.
    fn parts_in(&self, area: Rect) -> Layout {
        let layout = Layout::new(&self.view, &self.asker, area);
        let mut wrapped = self.wrapped.borrow_mut();
        let index = row_index(&mut wrapped, &self.view, layout.cols());
        layout.with_detail(index.details(), index.total())
    }
}

impl PluginViews {
    /// The most room `view` takes on a screen of `cols` x `rows`, or `None`
    /// when the screen is too small.
    pub(super) fn rect_of(&self, view: &View, cols: u16, rows: u16) -> Option<Rect> {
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
                    row: (usable - height) / 2,
                    col: (cols - width) / 2,
                    width,
                    height,
                }
            }
            ViewKind::PanelRight => {
                let width =
                    percent_of(cols, view.width.unwrap_or(self.sizes.panel_width), MIN_COLS);
                let height = percent_of(usable, view.height.unwrap_or(FULL), MIN_ROWS);
                Rect {
                    row: 0,
                    col: cols - width,
                    width,
                    height,
                }
            }
            // Drawn by `super::home`, never as a window.
            ViewKind::Home => return None,
            ViewKind::PanelBottom => {
                let width = percent_of(cols, view.width.unwrap_or(FULL), MIN_COLS);
                let height = percent_of(
                    usable,
                    view.height.unwrap_or(self.sizes.panel_height),
                    MIN_ROWS,
                );
                Rect {
                    row: usable - height,
                    col: cols - width,
                    width,
                    height,
                }
            }
        };
        Some(rect)
    }

    /// The parts of `open` as they are drawn on a screen of size `term`. A
    /// floating window is only as tall as its text needs.
    pub(super) fn layout_of(&self, open: &OpenView, term: (u16, u16)) -> Option<Layout> {
        let area = self.rect_of(&open.view, term.0, term.1)?;
        let layout = open.parts_in(area);
        if open.view.kind != ViewKind::Float {
            return Some(layout);
        }
        let mut wrapped = open.wrapped.borrow_mut();
        Some(layout.fit(row_index(&mut wrapped, &open.view, layout.cols()).total()))
    }

    /// The columns and rows of content `open` may fill on the screen. `None`
    /// while the screen is unknown or too small for the view.
    fn room_of(&self, open: &OpenView) -> Option<(u16, u16)> {
        let (cols, rows) = self.screen?;
        let area = self.rect_of(&open.view, cols, rows)?;
        let text = open.parts_in(area).text;
        Some((text.width, text.height))
    }

    /// The room of the view `id`, which the caller tells its plugin.
    pub(crate) fn tell_room(&mut self, id: ViewId) -> Option<(u16, u16)> {
        let mut all = self.views.iter().chain(&self.waiting);
        let room = self.room_of(all.find(|v| v.id == id)?);
        let mut all = self.views.iter_mut().chain(&mut self.waiting);
        all.find(|v| v.id == id)?.told = room;
        room
    }

    /// Takes the terminal's size and queues `ui/resized` for each view whose
    /// room is not the one its plugin was told.
    pub(crate) fn set_screen(&mut self, screen: Option<(u16, u16)>) {
        self.screen = screen.or(self.screen);
        for index in 0..self.views.len() {
            let open = &self.views[index];
            let Some(room) = self.room_of(open) else {
                continue;
            };
            if open.told == Some(room) {
                continue;
            }
            let (plugin, view) = (open.owner.clone(), open.id);
            self.views[index].told = Some(room);
            let (cols, rows) = room;
            self.outbox.push(Outgoing::Resized {
                plugin,
                params: UiResizedParams { view, cols, rows },
            });
        }
    }
}
