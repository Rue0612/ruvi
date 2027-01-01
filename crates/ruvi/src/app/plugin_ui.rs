//! The plugin dialogs, flows and reviews (External Plugin API v1) in the
//! event loop: their keys, clicks, tick and drawing. The state lives in
//! [`crate::external_plugins::PluginUi`].

use ruvi_tui::ui::docked_input::render_docked_input;
use ruvi_tui::ui::review::render_review_bar;
use ruvi_tui::ui::{
    CursorShape, MouseButton, MouseEvent, MouseKind, pending_badge_width, render_dialog,
};

use super::dialog::DialogOwner;
use crate::external_plugins::{Externals, PluginUi, dock_area, docked_status};
use crate::features::picker::Picker;
use crate::lsp::rename_box::RenameBox;
use crate::plugin::PluginHost;
use crate::*;

/// The time until the next frame of an animation (the preview tab's word or the
/// map's glide), or until a list's preview says that a file is late.
pub(crate) fn animation_wait(
    editor: &EditorState,
    services: &RuntimeServices,
    now: Instant,
) -> Option<std::time::Duration> {
    let glide = services.externals.as_ref().and_then(Externals::glide_wait);
    let picker = services.plugins.get::<Picker>();
    let preview = picker.and_then(|picker| picker.preview_wait(now));
    let tree = services.plugins.get::<FileTree>();
    let tree = tree.and_then(|tree| tree.preview_wait(now));
    [editor.animation_wait(now), glide, preview, tree]
        .into_iter()
        .flatten()
        .min()
}

/// Feeds a key to the review, home or flow on screen.
/// Returns `Some(redraw)` when one of them took it.
pub(crate) fn key(
    kp: KeyPress,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> Option<bool> {
    let externals = services.externals.as_mut()?;
    if tab_key(
        externals.plugin_ui_mut(),
        &services.plugins,
        kp,
        editor,
        modal,
    ) {
        if let Some(problem) = externals.plugin_ui_mut().take_image_notice() {
            modal.set_status_message(Some(problem));
        }
        if let Some(message) = super::pending::open_if_asked(editor, services) {
            modal.set_status_message(Some(message));
        }
        return Some(true);
    }
    let normal = is_idle(modal);
    externals.plugin_ui_key(kp, editor, normal).then_some(true)
}

/// Whether the editor is in Normal mode with no keys pending.
fn is_idle(modal: &ModalEngine) -> bool {
    modal.mode() == Mode::Normal && modal.pending_keys().is_empty()
}

/// Feeds a key to the text box, the home's menu or the map's cards of the
/// active tab. A window over the tab has the keyboard, so none of them gets
/// it then. Returns whether one of them took it.
pub(crate) fn tab_key(
    ui: &mut PluginUi,
    windows: &PluginHost,
    kp: KeyPress,
    editor: &mut EditorState,
    modal: &ModalEngine,
) -> bool {
    if windows.has_focus() {
        return false;
    }
    let normal = is_idle(modal);
    ui.input_key(kp, editor, normal)
        || (normal
            // `"+y` or `3y` started a copy, so its `y` approves nothing.
            && !modal.waits_for_key()
            && ui
                .chats
                .answer_key(kp, editor, modal.registry(), std::time::Instant::now()))
        || (normal && ui.home_key(kp, editor))
        || ui.menu_key(kp, editor)
        || ui.typing_key(kp, editor)
        || (normal && ui.card_key(kp, editor, modal.registry()))
        // After `f` or `"`, the next key is the one they wait for.
        || (normal
            && !modal.waits_for_key()
            && ui.whole_map_key(kp, editor, modal.registry()))
}

/// Whether the editor takes a paste: not when the docked input or the map's
/// text box of the active tab has the focus (it takes the text) or a plugin
/// view does, whose field takes it unless a question is over the view.
pub(crate) fn editor_takes_paste(
    text: &str,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) -> bool {
    if services.plugins.has_focus() {
        if editor.dialog().is_none() && super::questions::window_takes_paste(services) {
            services.plugins.handle_paste(text);
        }
        return false;
    }
    let taken = services.externals.as_mut().is_some_and(|ext| {
        let ui = ext.plugin_ui_mut();
        ui.docked.paste(text, editor) || ui.typing_paste(text, editor)
    });
    !taken
}

/// Feeds a mouse event to the map tab or the chat on screen: the map takes
/// left clicks, the chat clicks and the wheel. Returns whether the event was taken.
pub(crate) fn mouse(
    mouse: MouseEvent,
    editor: &mut EditorState,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) -> bool {
    if super::context_menu::right_click(mouse, services) {
        return true;
    }
    // A window over the tab, such as a menu, takes the mouse. A click that
    // came before the window was seen goes nowhere.
    if services.plugins.has_focus() {
        let click = matches!(mouse.kind, MouseKind::Down(_));
        return click && !super::questions::window_takes_click(services);
    }
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    let lines = MOUSE_SCROLL_LINES.cast_signed();
    let wheel = match mouse.kind {
        MouseKind::ScrollDown => Some(lines),
        MouseKind::ScrollUp => Some(-lines),
        _ => None,
    };
    if let Some(rows) = wheel {
        let step = move |at: usize, _| at.saturating_add_signed(rows.signum());
        if externals.plugin_ui_mut().select_pull(editor, step) {
            return true;
        }
        return externals.plugin_ui_mut().chat_wheel(editor, rows);
    }
    let at = (mouse.column, mouse.row);
    match mouse.kind {
        MouseKind::Down(MouseButton::Left) => {
            if super::pending::badge_hit(editor, grid, at, externals) {
                super::pending::open(editor, services);
                return true;
            }
            if externals.plugin_ui_mut().home_click(editor, at) {
                let _ = super::pending::open_if_asked(editor, services);
                return true;
            }
            externals.plugin_ui_mut().pull_list_click(editor, at)
                || externals.plugin_ui_mut().chat_click(editor, at)
                || externals.plugin_ui_click(editor, at)
        }
        MouseKind::Drag(MouseButton::Left) if externals.plugin_ui_drag(editor, at) => true,
        MouseKind::Up(MouseButton::Left) if externals.plugin_ui_release() => true,
        MouseKind::Drag(_) | MouseKind::Up(_) => externals.plugin_ui().over_chat(editor, at),
        _ => false,
    }
}

/// After the plugins' calls were served: closes the dialog of a plugin that
/// stopped, sends the notifications, and shows the next queued `ui/confirm`
/// when it may open ([`super::questions::may_open`]). Returns whether the screen
/// changed.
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
    super::pull_list::tick(services);
    let Some(externals) = services.externals.as_mut() else {
        return redraw;
    };
    externals
        .plugin_ui_mut()
        .sync_home_hints(editor, modal.registry());
    externals
        .plugin_ui_mut()
        .sync_pull_hints(editor, modal.registry());
    let chats = &mut externals.plugin_ui_mut().chats;
    chats.sync_place_keys(editor, modal.registry());
    externals
        .plugin_ui_mut()
        .sync_card_keys(editor, modal.registry());
    externals.plugin_ui_mut().sync_list_keys(modal.registry());
    redraw |= ask_next(editor, modal, services);
    redraw | super::questions::show_windows(editor, modal, services)
}

/// Shows the next queued `ui/confirm` when it may open
/// ([`super::questions`]), and puts one back whose window is gone while the
/// user has a text under it. Returns whether the screen changed.
fn ask_next(editor: &mut EditorState, modal: &ModalEngine, services: &mut RuntimeServices) -> bool {
    use super::questions::{lost_its_window, may_open, may_open_over_window};

    let mut redraw = false;
    if let Some(DialogOwner::PluginConfirm(asked)) = services.dialog.owner() {
        let plugin = asked.plugin.clone();
        if lost_its_window(&plugin, editor, modal, services)
            && let Some(externals) = services.externals.as_mut()
        {
            externals.plugin_ui_mut().confirms.put_back();
            redraw = services.dialog.close_if_plugin(editor, &plugin);
        }
    }
    let of = if may_open(editor, modal, services) {
        None
    } else {
        let Some(plugin) = may_open_over_window(editor, modal, services) else {
            return redraw;
        };
        Some(plugin)
    };
    if let Some(externals) = services.externals.as_mut()
        && services.dialog.try_present_confirm(
            editor,
            &mut externals.plugin_ui_mut().confirms,
            of.as_deref(),
        )
    {
        services.questions.opened(Instant::now());
        redraw = true;
    }
    redraw
}

/// Whether the user started working: Insert mode, or anything but the
/// blank buffer. Either one removes the home screen for good.
pub(crate) fn is_working(editor: &EditorState, modal: &ModalEngine) -> bool {
    modal.mode() == Mode::Insert || !is_blank(editor)
}

/// Whether the editor shows an empty, unnamed, unchanged buffer, and not a
/// plugin's view: the only state the home screen covers.
pub(crate) fn is_blank(editor: &EditorState) -> bool {
    let buffer = editor.active_buffer();
    !editor.is_view_buffer(editor.active_buffer_id())
        && buffer.path().is_none()
        && !buffer.is_dirty()
        && buffer.len_bytes() == 0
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

/// Draws the plugin views and the flow over the editor. The dialog goes on
/// top again, so a question is never hidden.
pub(crate) fn render(
    services: &RuntimeServices,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let ui = services.externals.as_ref().map(Externals::plugin_ui);
    draw_layers(ui, &services.plugins, editor, grid, theme);
}

/// Draws what takes the place of the active tab's text: the home screen, the
/// review bar, the chat or the map. It goes under the messages and the
/// command line, whose boxes are taller than the last row.
pub(crate) fn draw_tab(ui: &PluginUi, editor: &EditorState, grid: &mut CellGrid, theme: &UiTheme) {
    render_docked(ui, editor, grid, theme);
    ui.home.render(grid, theme);
    render_chat_tab(ui, editor, grid, theme);
    ui.render_home(editor, grid, theme);
    ui.render_pull_list(editor, grid, theme);
    if ui.in_map_tab(editor) {
        ui.maps.render(&ui.flows, &ui.reviews, editor, grid, theme);
    }
}

/// The layers of [`render`], bottom to top: plugin windows and ruvi's own
/// floats (the pickers) go over [`draw_tab`].
pub(crate) fn draw_layers(
    ui: Option<&PluginUi>,
    plugins: &PluginHost,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if plugins.has_focus() {
        if let Some(rename) = plugins.get::<RenameBox>() {
            rename.open_at(grid.cursor_pos());
        }
        // The text box below no longer has the keyboard.
        if !plugins.keeps_cursor() {
            grid.set_cursor(None, CursorShape::Block);
        }
    }
    plugins.render(grid, theme);
    if let Some(ui) = ui.filter(|ui| ui.step_card_here(editor)) {
        ui.flows.render(grid, theme);
    }
    if let Some(dialog) = editor.dialog() {
        render_dialog(dialog, grid, theme);
    }
}

fn render_chat_tab(ui: &PluginUi, editor: &EditorState, grid: &mut CellGrid, theme: &UiTheme) {
    if ui.chats.here(editor) {
        let focused = ui.docked.has_focus(editor.active_tab_id());
        ui.chats.render(editor, grid, theme, focused);
        if let Some(map) = ui.chats.map_here(editor) {
            ui.maps.render_over_chat(map, editor, grid, theme);
        }
    }
}

/// Draws the review bar or the docked input of the active tab in the rows
/// its layout keeps free below the windows, with the cursor in the input
/// when it has the focus and its status in the statusline.
pub(crate) fn render_docked(
    ui: &PluginUi,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let tab = editor.active_tab_id();
    let area = dock_area(editor);
    if ui.render_list_bar(editor, grid, theme) {
        return;
    }
    if let Some(snapshot) = ui.reviews.snapshot_in_tab(tab) {
        let owner = ui.reviews.owner_in_tab(tab).unwrap_or_default();
        render_review_bar(&snapshot, area, grid, &theme.for_plugin(owner));
        return;
    }
    let Some(input) = ui.docked.inputs.get(&tab) else {
        return;
    };
    if let Some(cursor) = render_docked_input(&input.view(), area, grid, theme) {
        grid.set_cursor(Some(cursor), CursorShape::Bar);
    }
    if let Some(statusline) = area.row.checked_sub(1) {
        let badge = pending_badge_width(ui.chats.pending_count(), area.width);
        let end = area.col + area.width - badge;
        let theme = theme.for_plugin(&input.plugin);
        docked_status::render(&input.status, statusline, end, grid, &theme);
    }
}

/// Says that a review arrived, and takes that message back once the user is
/// looking at the review. Returns whether the message changed.
pub(crate) fn announce(ui: &mut PluginUi, editor: &EditorState, modal: &mut ModalEngine) -> bool {
    let arrived = ui.take_announcement();
    let changed = arrived.is_some();
    if changed {
        modal.set_status_message(arrived);
    }
    let seen = ui.is_seen(modal.status_message(), editor);
    if seen {
        modal.set_status_message(None);
    }
    changed || seen
}

#[cfg(test)]
#[path = "plugin_ui_tests.rs"]
mod tests;
