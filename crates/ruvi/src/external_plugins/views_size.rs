//! Tells plugins how much room their views have (`ui/open`, `ui/resized`),
//! so that they can lay their lines out for it.

use super::super::views_draw::text_width;
use super::{MIN_COLS, Outgoing, PluginViews, UiResizedParams, View, ViewId, content_rows};

impl PluginViews {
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
        let index = self.views.iter().position(|v| v.id == id)?;
        let room = self.room_of(&self.views[index].view);
        self.views[index].told = room;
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
