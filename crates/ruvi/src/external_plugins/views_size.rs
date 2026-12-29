//! Where a view is drawn, and how much room their views have (`ui/open`, `ui/resized`),
//! so that they can lay their lines out for it.

use super::super::views_draw::text_width;
use super::{
    FULL, MIN_COLS, MIN_ROWS, Outgoing, PluginViews, RESERVED_BOTTOM_ROWS, Rect, UiResizedParams,
    View, ViewId, ViewKind, content_rows,
};

/// `part` percent of `total`, at least `min` and at most `total`.
fn percent_of(total: u16, part: u8, min: u16) -> u16 {
    let value = u32::from(total) * u32::from(part.clamp(1, FULL)) / u32::from(FULL);
    u16::try_from(value).unwrap_or(total).max(min).min(total)
}

impl PluginViews {
    /// Where `view` is drawn on a screen of `cols` x `rows`, or `None` when
    /// the screen is too small.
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
                    top: usable - height,
                    left: cols - width,
                    width,
                    height,
                }
            }
        };
        Some(rect)
    }

    /// The columns and rows of content of `view` on the screen, as it is
    /// drawn. `None` while the screen is unknown or too small for the view.
    fn room_of(&self, view: &View) -> Option<(u16, u16)> {
        let (cols, rows) = self.screen?;
        let rect = self.rect_of(view, cols, rows)?;
        debug_assert!(rect.width >= MIN_COLS);
        let inner = usize::from(rect.width.saturating_sub(2));
        let width = u16::try_from(text_width(inner, view.list)).unwrap_or(u16::MAX);
        let height = u16::try_from(content_rows(view, rect)).unwrap_or(u16::MAX);
        Some((width, height))
    }

    /// The room of the view `id`, which the caller tells its plugin.
    pub(crate) fn tell_room(&mut self, id: ViewId) -> Option<(u16, u16)> {
        let mut all = self.views.iter().chain(&self.waiting);
        let room = self.room_of(&all.find(|v| v.id == id)?.view);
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
            let Some(room) = self.room_of(&open.view) else {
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
