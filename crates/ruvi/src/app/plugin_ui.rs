//! The plugin dialogs, flows and reviews (External Plugin API v1) in the
//! event loop: their keys, clicks, tick and drawing. The state lives in
//! [`crate::external_plugins::PluginUi`].

use ruvi_core::layout::Rect;
use ruvi_tui::ui::docked_input::render_docked_input;
use ruvi_tui::ui::review::render_review;
use ruvi_tui::ui::{CursorShape, MouseButton, MouseEvent, MouseKind, render_dialog};

use crate::external_plugins::{Externals, PluginUi, ReviewKeyOutcome};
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
    let ui = externals.plugin_ui_mut();
    if ui.reviews.store().active().is_none() && ui.docked.key(kp, editor, normal) {
        return Some(true);
    }
    match externals.plugin_ui_key(kp, editor, normal) {
        ReviewKeyOutcome::NotHandled => None,
        ReviewKeyOutcome::Handled => Some(true),
        ReviewKeyOutcome::Message(message) => {
            modal.set_status_message(Some(message));
            Some(true)
        }
    }
}

/// Whether the editor takes a paste: not when the docked input of the
/// active tab has the focus (it takes the text) or a plugin view does.
pub(crate) fn editor_takes_paste(
    text: &str,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) -> bool {
    let docked = services
        .externals
        .as_mut()
        .is_some_and(|ext| ext.plugin_ui_mut().docked.paste(text, editor));
    !docked && !services.plugins.has_focus()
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
    let mut redraw = externals.dismiss_home(is_working(editor, modal));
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

/// Whether the user started working: Insert mode, or anything but the
/// blank buffer. Either one removes the home screen for good.
pub(crate) fn is_working(editor: &EditorState, modal: &ModalEngine) -> bool {
    modal.mode() == Mode::Insert || !is_blank(editor)
}

/// Whether the editor shows an empty, unnamed, unchanged buffer: the only
/// state the home screen covers.
fn is_blank(editor: &EditorState) -> bool {
    let buffer = editor.active_buffer();
    buffer.path().is_none() && !buffer.is_dirty() && buffer.len_bytes() == 0
}

/// The plugin to ask for the home screen (`home` in `config.toml`), or
/// `None` when `home` is empty or Ruvi starts with a file, a directory or
/// text on stdin (decision 0019).
pub(crate) fn home_plugin<'a>(
    config: &'a RuviConfig,
    cli: &ParsedCli,
    editor: &EditorState,
) -> Option<&'a str> {
    let asked = cli.files.is_empty() && cli.pending_tree_dir.is_none() && is_blank(editor);
    (asked && !config.home.is_empty()).then_some(config.home.as_str())
}

/// Draws the home screen, then the plugin views, the review and the flow
/// over the editor. The dialog goes on top again, so a question is never
/// hidden.
pub(crate) fn render(
    services: &RuntimeServices,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let ui = services.externals.as_ref().map(Externals::plugin_ui);
    if let Some(ui) = ui {
        render_docked(ui, editor, grid, theme);
        ui.home.render(grid, theme);
    }
    services.plugins.render(grid, theme);
    let Some(ui) = ui else {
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

/// Draws the docked input of the active tab in the rows its layout keeps
/// free below the windows, with the cursor in it when it has the focus.
fn render_docked(ui: &PluginUi, editor: &EditorState, grid: &mut CellGrid, theme: &UiTheme) {
    let tab = editor.active_tab_id();
    let Some(input) = ui.docked.inputs.get(&tab) else {
        return;
    };
    let content = editor.last_layout_area();
    let area = Rect {
        row: content.row + content.height,
        col: content.col,
        width: content.width,
        height: editor.tab_dock_rows(tab),
    };
    if let Some(cursor) = render_docked_input(&input.view(), area, grid, theme) {
        grid.set_cursor(Some(cursor), CursorShape::Bar);
    }
}
