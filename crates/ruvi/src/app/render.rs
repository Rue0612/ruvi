//! Drawing one frame: syncs the viewports and syntax, snapshots the editor
//! and hands the grid to the frontend.

use ruvi_tui::ui::dialog_window;

use crate::external_plugins::views::{self, PluginViews};
use crate::features::packages::Packages;
use crate::features::picker::Picker;
use crate::*;

/// The screen as the key hints panel sees it.
pub(crate) fn key_hints_screen(grid: &CellGrid) -> which_key::Screen {
    which_key::Screen {
        cols: grid.width(),
        rows: grid.height(),
        cursor: grid.cursor_pos(),
    }
}

pub(crate) fn render_frame_with_tree<F: Frontend>(
    editor: &mut EditorState,
    modal: &ModalEngine,
    theme: &UiTheme,
    grid: &mut CellGrid,
    frontend: &mut F,
    overlay: Option<&RuntimeServices>,
) -> Result<(), UiError> {
    // The list of open tabs shows the one selected in it behind itself.
    let peeked = overlay
        .and_then(|services| services.plugins.get::<Picker>())
        .and_then(Picker::peeked_tab);
    match peeked {
        Some(tab) => editor.with_tab_shown(tab, |editor| {
            draw_frame(editor, modal, theme, grid, frontend, overlay)
        }),
        None => draw_frame(editor, modal, theme, grid, frontend, overlay),
    }
}

fn draw_frame<F: Frontend>(
    editor: &mut EditorState,
    modal: &ModalEngine,
    theme: &UiTheme,
    grid: &mut CellGrid,
    frontend: &mut F,
    overlay: Option<&RuntimeServices>,
) -> Result<(), UiError> {
    let (term_cols, term_rows) = frontend.size().unwrap_or((grid.width(), grid.height()));
    if term_cols != grid.width() || term_rows != grid.height() {
        grid.resize(term_cols, term_rows);
    }
    if let Some(services) = overlay {
        crate::app::side_panel::place(editor, services, (term_cols, term_rows));
    }
    if viewports_need_sync(editor, term_cols, term_rows) {
        sync_viewport(editor, term_cols, term_rows);
    }
    editor.sync_syntax(SYNTAX_FRAME_BUDGET);
    editor.sync_diagnostic_lines();
    let mode = modal.mode();
    editor.prune_cursor_float(mode == Mode::Normal);
    if mode != Mode::Insert {
        editor.set_completion_menu(None);
    }
    if !matches!(mode, Mode::Insert | Mode::Select) {
        editor.set_signature(None);
    }
    editor.set_visual_selection(modal.visual_selection_snapshot(editor));
    let chat_label = overlay
        .and_then(|services| services.externals.as_ref())
        .and_then(|ext| ext.plugin_ui().chat_mode_label(editor))
        .filter(|_| modal.mode() == Mode::Normal);
    let program_status = overlay.and_then(|services| services.programs.status_line(term_cols));
    let mut snapshot = editor.render_snapshot(
        chat_label.unwrap_or_else(|| modal.mode_label()),
        modal.cmdline_snapshot(),
        program_status.as_deref().or_else(|| modal.status_message()),
    );
    snapshot.status_msg_error = program_status.is_none() && modal.message_is_error();
    snapshot.macro_recording = modal.recording_register();
    snapshot.pending_cmd = modal.pending_command();
    snapshot.statusline.pending = overlay
        .and_then(|services| services.externals.as_ref())
        .map_or(0, |ext| ext.plugin_ui().chats.pending_count());
    // The packages screen says what runs itself, and would cover half of the
    // progress window.
    if overlay.is_some_and(|services| {
        services
            .plugins
            .get::<Packages>()
            .is_some_and(Packages::is_open)
    }) {
        snapshot.progress = None;
    }
    render_snapshot_with_panel(&snapshot, grid, theme, |grid| {
        let Some(services) = overlay else { return };
        // The panel keeps its cursor for later; here it stays the text's.
        let (cursor, shape) = (grid.cursor_pos(), grid.cursor_shape());
        crate::app::side_panel::draw(services, grid, theme);
        grid.set_cursor(cursor, shape);
        if let Some(externals) = services.externals.as_ref() {
            app::plugin_ui::draw_tab(externals.plugin_ui(), editor, grid, theme);
        }
        if let Some(menu) = services.plugins.get::<app::context_menu::EditorMenu>() {
            menu.note_cursor(grid.cursor_pos());
        }
    });
    if let Some(services) = overlay {
        app::plugin_ui::render(services, editor, grid, theme);
    }
    theme.color_cursor(grid);
    frontend.render(grid)?;
    // Only what reached the screen counts as read.
    if editor.dialog().is_none()
        && let Some(services) = overlay
        && !services.plugins.has_focus()
        && let Some(externals) = services.externals.as_ref()
    {
        let now = std::time::Instant::now();
        externals.plugin_ui().chats.note_shown(editor, now);
        externals.plugin_ui().note_code_shown(editor, now);
    }
    if let Some(services) = overlay
        && let Some(views) = services.plugins.get::<PluginViews>()
    {
        let front = services.plugins.focused() == Some(views::PLUGIN_NAME);
        let clear = front && editor.dialog().is_none();
        let size = (grid.width(), grid.height());
        views.note_shown(size, clear, std::time::Instant::now());
    }
    if let Some(dialog) = editor.dialog_mut()
        && let Some(window) = dialog_window(dialog, grid.width(), grid.height())
    {
        dialog.shown(window);
    }
    Ok(())
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
