//! The pending list (decision 0032): collects what waits for the user from
//! the plugins' chats and shows it in the picker.

use ruvi_core::editor::TabId;
use ruvi_tui::ui::pending_badge_width;

use crate::external_plugins::{Externals, PENDING, is_chat_command, is_home_command};
use crate::features::picker::{self, Picker};
use crate::*;

/// Told when the list is asked for with nothing to show.
const NOTHING_PENDING: &str = "Nothing pending";

/// Runs chat, home or map command `id`, or opens the pending list. Returns the
/// message to show, if any.
pub(crate) fn command(
    id: &str,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) -> Option<String> {
    if id == PENDING {
        return open(editor, services);
    }
    let ui = services.externals.as_mut()?.plugin_ui_mut();
    if is_chat_command(id) {
        return ui.chat_command(id, editor);
    }
    if is_home_command(id) {
        return ui
            .home_command(id, editor)
            .or_else(|| open_if_asked(editor, services));
    }
    ui.map_command(id, editor)
}

/// Opens the pending list when the user chose it in a home's menu.
pub(crate) fn open_if_asked(
    editor: &EditorState,
    services: &mut RuntimeServices,
) -> Option<String> {
    let homes = &mut services.externals.as_mut()?.plugin_ui_mut().homes;
    std::mem::take(&mut homes.wants_pending)
        .then(|| open(editor, services))
        .flatten()
}

/// Opens the pending list, when something waits.
pub(crate) fn open(editor: &EditorState, services: &mut RuntimeServices) -> Option<String> {
    let items = services
        .externals
        .as_ref()
        .map(|ext| ext.plugin_ui().chats.pending_items(editor))
        .unwrap_or_default();
    if items.is_empty() {
        return Some(NOTHING_PENDING.to_owned());
    }
    services.plugins.load(picker::PLUGIN_NAME);
    services.plugins.get_mut::<Picker>()?.open_pending(items);
    None
}

/// Whether screen cell `at` is on the "N pending" of the active window's
/// statusline.
pub(crate) fn badge_hit(
    editor: &mut EditorState,
    grid: &CellGrid,
    at: (u16, u16),
    externals: &Externals,
) -> bool {
    let pending = externals.plugin_ui().chats.pending_count();
    let active = editor.active_window_id();
    let (rects, _, _) = editor.compute_tab_layout(grid.width(), grid.height());
    let Some(window) = rects.iter().find(|w| w.window_id == active) else {
        return false;
    };
    let rect = window.rect;
    let width = pending_badge_width(pending, rect.width);
    let end = rect.col + rect.width;
    at.1 + 1 == rect.row + rect.height && at.0 >= end - width && at.0 < end
}

/// Goes to the waiting block chosen in the list.
pub(crate) fn go_to(
    tab: TabId,
    block: u64,
    editor: &mut EditorState,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let ui = externals.plugin_ui_mut();
    if ui.chats.go_to(editor, tab, block) {
        // The chat takes the keys, not its text box.
        ui.docked.set_focus(tab, false);
    }
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
}
