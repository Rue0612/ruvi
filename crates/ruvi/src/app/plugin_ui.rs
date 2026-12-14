//! The plugin dialogs, flows and reviews (External Plugin API v1) in the
//! event loop: their keys, clicks, tick and drawing. The state lives in
//! [`crate::external_plugins::PluginUi`].

use ruvi_tui::ui::review::render_review;
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, render_dialog};

use crate::external_plugins::{Externals, ReviewKeyOutcome};
use crate::*;

/// Feeds a key to the package question, the review or the flow on screen.
/// Returns `Some(redraw)` when one of them took it.
pub(crate) fn key(
    kp: KeyPress,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> Option<bool> {
    let externals = services.externals.as_mut()?;
    if let Some(message) = externals.package_key(kp) {
        if !message.is_empty() {
            editor.set_confirm_prompt(None);
            modal.set_status_message(Some(message));
        }
        return Some(true);
    }
    let normal = modal.mode() == Mode::Normal && modal.pending_keys().is_empty();
    match externals.plugin_ui_key(kp, editor, normal) {
        ReviewKeyOutcome::NotHandled => None,
        ReviewKeyOutcome::Handled => Some(true),
        ReviewKeyOutcome::Message(message) => {
            modal.set_status_message(Some(message));
            Some(true)
        }
    }
}

/// Feeds a mouse event to the review or the flow on screen. The review takes
/// every event; a flow in map mode takes left clicks. Returns whether the
/// event was taken.
pub(crate) fn mouse(
    mouse: MouseEvent,
    editor: &mut EditorState,
    screen: (u16, u16),
    services: &mut RuntimeServices,
) -> bool {
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    if externals.plugin_ui().reviews.store().active().is_some() {
        return true;
    }
    mouse.kind == MouseKind::Down(MouseButton::Left)
        && externals.plugin_ui_click(editor, screen, (mouse.column, mouse.row))
}

/// After the plugins' calls were served: closes the dialog of a plugin that
/// stopped, sends the notifications, and shows the next queued `ui/confirm`
/// (only in Normal mode and when no other question is open, like the
/// language server trust question). Returns whether the screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    let mut redraw = false;
    for plugin in externals.stopped_ui_owners() {
        let confirms = &mut externals.plugin_ui_mut().confirms;
        let dropped = services.dialog.drop_plugin(editor, confirms, &plugin);
        redraw |= dropped.active_dropped;
        dropped.cancel_all();
    }
    redraw |= externals.flush_plugin_ui(editor).redraw;
    if modal.mode() == Mode::Normal && !modal.has_pending_confirm() {
        let confirms = &mut externals.plugin_ui_mut().confirms;
        redraw |= services.dialog.try_present_confirm(editor, confirms);
    }
    redraw
}

/// Draws the plugin views, the review and the flow over the editor. The
/// dialog goes on top again, so a question is never hidden.
pub(crate) fn render(
    services: &RuntimeServices,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    services.plugins.render(grid, theme);
    let Some(ui) = services.externals.as_ref().map(Externals::plugin_ui) else {
        return;
    };
    if let Some(snapshot) = ui.reviews.active_snapshot() {
        let _ = render_review(&snapshot, grid, theme);
    }
    ui.flows.render(grid, theme);
    if ui.has_overlay()
        && let Some(dialog) = editor.dialog()
    {
        render_dialog(dialog, grid, theme);
    }
}
