//! The picker's [`Plugin`] wiring: commands, keys, mouse and drawing.

use ruvi_core::list_scroll::editor_scrolloff;
use ruvi_modal::{CommandId, KeyPress};
use ruvi_tui::ui::{CellGrid, MouseEvent, MouseKind, UiTheme};

use super::{FILES_COMMAND, GREP_COMMAND, PLUGIN_NAME, Picker};
use crate::plugin::{Plugin, PluginContext};

/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: usize = 3;

impl Plugin for Picker {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
        if let Some(root) = self.tab_root.follow(cx.tab_root) {
            self.root = root;
        }
        match cmd.as_str() {
            FILES_COMMAND => self.open(),
            GREP_COMMAND => self.open_grep(),
            _ => return false,
        }
        true
    }

    fn has_focus(&self) -> bool {
        self.is_open()
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        self.scrolloff = editor_scrolloff(cx.editor);
        self.handle_key_inner(key, cx);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        self.poll();
        if self.chooses() && self.choosing_mouse(mouse, cx) {
            return true;
        }
        let rows = match mouse.kind {
            MouseKind::ScrollDown => WHEEL_ROWS.cast_signed(),
            MouseKind::ScrollUp => -WHEEL_ROWS.cast_signed(),
            _ => return false,
        };
        // Over the text, the wheel moves the text.
        if !self.preview.wheel(mouse, rows) {
            self.move_and_notify(rows, cx);
        }
        self.scrolloff = editor_scrolloff(cx.editor);
        true
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        self.render_into_grid(grid, theme);
    }
}
