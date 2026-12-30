//! The debugger's screen in the editor's layout ([`crate::debug_view`]).

use std::collections::BTreeMap;

use super::{EditorState, WindowState, visible_buffer_rows};
use crate::buffer::Buffer;
use crate::coords::BufferRow;
use crate::debug_view::{DebugAreas, DebugInk, DebugView};
use crate::layout::Rect;

/// Where the program stopped, on the rows a window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowStop {
    /// The line that runs next.
    pub row: Option<BufferRow>,
    /// Whether the program can't go on from there.
    pub failed: bool,
    /// Values to show after the end of each line.
    pub values: BTreeMap<BufferRow, Vec<(DebugInk, String)>>,
}

impl EditorState {
    /// What the debugger shows.
    #[must_use]
    pub const fn debug_view(&self) -> Option<&DebugView> {
        self.debug_view.as_ref()
    }

    /// Changes what the debugger shows; `None` closes its screen. Returns
    /// whether that changed anything.
    pub fn set_debug_view(&mut self, view: Option<DebugView>) -> bool {
        let changed = self.debug_view != view;
        self.debug_view = view;
        changed
    }

    /// Where the debugger's parts are on the screen.
    #[must_use]
    pub const fn shown_debug_areas(&self) -> DebugAreas {
        self.last_debug_areas
    }

    /// The debugger's screen, where it shows: next to files, not next to a
    /// view that Ruvi draws, such as a plugin's chat.
    pub(super) fn shown_debug_view(&self) -> Option<&DebugView> {
        let view = self.debug_view.as_ref()?;
        (!self.is_view_buffer(self.active_buffer_id())).then_some(view)
    }

    /// Whether the debugger's panel is open here: it takes the place of the
    /// other panel beside the windows.
    pub(super) fn debug_panel_open(&self) -> bool {
        self.shown_debug_view().is_some_and(|v| v.panel.is_some())
    }

    /// What the windows keep of `content`, and where the debugger's parts go.
    #[must_use]
    pub fn debug_areas(&self, content: Rect) -> (Rect, DebugAreas) {
        // A list's panel is no window beside the code.
        let ids = self.tab_pages[&self.active_tab].root.window_ids();
        let alone = ids.len() - self.panels_among(&ids).len() == 1;
        self.shown_debug_view()
            .map_or((content, DebugAreas::default()), |view| {
                view.split(content, alone)
            })
    }

    /// The problem that stopped the program and its row, for the windows that
    /// show `buf`.
    pub(super) fn stop_problem(view: Option<&DebugView>, buf: &Buffer) -> Option<(usize, String)> {
        let stop = view?.stop.as_ref()?;
        let problem = stop.problem.clone()?;
        let here = buf.path() == Some(&stop.path) && stop.row < buf.rope().len_lines();
        here.then_some((stop.row, problem))
    }

    /// Where the program stopped, if `win` shows that file.
    pub(super) fn window_stop(&self, win: &WindowState, buf: &Buffer, height: u16) -> WindowStop {
        let stop = self
            .debug_view
            .as_ref()
            .and_then(|view| view.stop.as_ref())
            .filter(|stop| buf.path() == Some(&stop.path));
        let Some(stop) = stop else {
            return WindowStop::default();
        };
        let rows = visible_buffer_rows(win, height);
        let values = stop.values.range(rows.clone());
        WindowStop {
            row: rows.contains(&stop.row).then_some(BufferRow(stop.row)),
            failed: stop.problem.is_some(),
            values: values
                .map(|(&row, text)| (BufferRow(row), text.clone()))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug_view::DebugStop;

    #[test]
    fn the_stop_shows_only_in_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.rs");
        std::fs::write(&path, "one\ntwo\n").unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&path).unwrap();
        let mut stop = DebugStop {
            path,
            row: 1,
            values: [(0, vec![(DebugInk::Faint, "a = 1".to_owned())])].into(),
            problem: None,
        };
        let view = |stop: &DebugStop| {
            Some(DebugView {
                stop: Some(stop.clone()),
                ..DebugView::default()
            })
        };
        assert!(editor.set_debug_view(view(&stop)));
        assert!(!editor.set_debug_view(view(&stop)));
        editor.sync_visible_viewports(80, 24, |_, _| 0);
        let shown = editor.render_snapshot("NORMAL", None, None);
        assert_eq!(shown.windows[0].stop.row, Some(BufferRow(1)));
        assert_eq!(shown.windows[0].stop.values[&BufferRow(0)][0].1, "a = 1");
        stop.path = dir.path().join("b.rs");
        assert!(editor.set_debug_view(view(&stop)));
        let shown = editor.render_snapshot("NORMAL", None, None);
        assert_eq!(shown.windows[0].stop, WindowStop::default());
    }

    #[test]
    fn the_panel_moves_the_windows() {
        let mut editor = EditorState::new();
        let (_, _, full) = editor.compute_tab_layout(100, 30);
        editor.set_debug_view(Some(DebugView {
            panel: Some(Vec::new()),
            ..DebugView::default()
        }));
        let (rects, _, area) = editor.compute_tab_layout(100, 30);
        assert_eq!(area.col + area.width, full.width);
        assert_eq!(rects[0].rect, area);
        let (_, areas) = editor.render_snapshot("NORMAL", None, None).debug.unwrap();
        assert_eq!(areas, DebugAreas::default(), "no layout yet");
        editor.sync_visible_viewports(100, 30, |_, _| 0);
        let (_, areas) = editor.render_snapshot("NORMAL", None, None).debug.unwrap();
        assert_eq!(areas.panel.unwrap().width, area.col);
    }
}
