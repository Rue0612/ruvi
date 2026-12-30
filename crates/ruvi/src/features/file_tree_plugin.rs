//! The file tree as a plugin of the host.

use ruvi_core::list_scroll::editor_scrolloff;
use ruvi_modal::{CommandId, KeyPress};
use ruvi_tui::ui::{CellGrid, MouseEvent, UiTheme, draw_context_menu};

use super::{FileTree, FileTreeOutcome, PLUGIN_NAME};
use crate::plugin::{HostRequest, Plugin, PluginContext, PluginEvent};

impl FileTree {
    /// Turns an action outcome into requests for the host.
    fn request_outcome(&mut self, outcome: FileTreeOutcome, cx: &mut PluginContext<'_>) {
        match outcome {
            FileTreeOutcome::None | FileTreeOutcome::Close => {}
            FileTreeOutcome::OpenFile(path) => {
                self.leave_or_close();
                cx.request(HostRequest::OpenFile(path));
            }
            FileTreeOutcome::CommandLine => {
                cx.request(HostRequest::CommandLine(String::new()));
            }
            FileTreeOutcome::YankPath(path) => {
                cx.request(HostRequest::Message(format!("Yanked {path}")));
                cx.request(HostRequest::Yank(path));
            }
            FileTreeOutcome::Renamed { old_path, new_path } => {
                cx.request(HostRequest::PathRenamed { old_path, new_path });
            }
            FileTreeOutcome::Deleted(path) => {
                cx.request(HostRequest::Message(format!("Trashed {}", path.display())));
                cx.request(HostRequest::PathRemoved(path));
            }
            FileTreeOutcome::Message(msg) => cx.request(HostRequest::Message(msg)),
        }
    }
}

impl Plugin for FileTree {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
        self.follow_tab_root(cx.tab_root);
        self.set_term_size(cx.term_size);
        let outcome = if cmd.as_str() == "file_tree.menu" {
            self.open_menu_at_selected(cx.registry)
        } else {
            Self::handle_command(self, cmd)
        };
        self.read_hints(cx.registry);
        self.sync_scroll(cx);
        self.request_outcome(outcome, cx);
        true
    }

    fn has_focus(&self) -> bool {
        self.is_open() && self.side.has_keys()
    }

    fn release_keys(&mut self) -> bool {
        self.leave_or_close();
        true
    }

    fn on_event(&mut self, _event: &PluginEvent, _cx: &mut PluginContext<'_>) {
        // A sidebar stays open while files are written.
        if self.is_open() {
            self.reread();
        }
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        self.set_term_size(cx.term_size);
        self.dismiss_unrenderable_menu(cx.term_size);
        let outcome = if self.is_prompt_active() {
            self.handle_prompt_key(key)
        } else {
            self.handle_popup_key(key, cx.registry)
        };
        self.read_hints(cx.registry);
        self.sync_scroll(cx);
        self.request_outcome(outcome, cx);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        let (cols, rows) = cx.term_size;
        self.set_term_size(cx.term_size);
        self.scrolloff = editor_scrolloff(cx.editor);
        match self.handle_mouse_with_registry(mouse, cols, rows, Some(cx.registry)) {
            Some(outcome) => {
                self.request_outcome(outcome, cx);
                true
            }
            None => false,
        }
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        self.set_term_size((grid.width(), grid.height()));
        if self.is_open() {
            // The sidebar itself is drawn with the windows, under what floats.
            if self.side.is_docked() {
                self.show_sidebar_cursor(grid);
            } else {
                self.render_into_grid(grid, theme);
            }
            if let Some(menu) = self.menu() {
                draw_context_menu(grid, theme, menu);
            }
        }
    }
}
