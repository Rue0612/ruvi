//! The panel at the left of the windows: keeps the editor's layout in step
//! with the file tree's sidebar, and hands it its keys and mouse.

use std::path::Path;

use crate::features::file_tree::{self, sidebar::SidebarMouse};
use crate::*;

/// Keeps the sidebar's columns for the frame being drawn and tells the tree
/// where it is.
pub(crate) fn place(
    editor: &mut EditorState,
    services: &RuntimeServices,
    (cols, rows): (u16, u16),
) {
    let tree = services.plugins.get::<FileTree>();
    editor.set_side_panel(tree.and_then(FileTree::sidebar_width));
    if let Some(tree) = tree {
        tree.place(editor.side_panel(cols, rows));
    }
}

/// Draws the sidebar, under all that floats over the windows.
pub(crate) fn draw(services: &RuntimeServices, grid: &mut CellGrid, theme: &UiTheme) {
    if let Some(tree) = services.plugins.get::<FileTree>() {
        tree.draw_sidebar(grid, theme);
    }
}

/// Keeps an open sidebar on the root of the tab on screen. Returns whether
/// that changed it.
pub(crate) fn follow_tab(editor: &EditorState, services: &mut RuntimeServices) -> bool {
    let root = services.externals.as_ref();
    let root = root.and_then(|ext| ext.active_tab_root(editor));
    services
        .plugins
        .get_mut::<FileTree>()
        .is_some_and(|tree| tree.sidebar_width().is_some() && tree.follow_tab_root(root))
}

/// Reads the folders of an open sidebar again, after files may have changed.
pub(crate) fn reload(plugins: &mut PluginHost) {
    if let Some(tree) = plugins.get_mut::<FileTree>()
        && tree.sidebar_width().is_some()
    {
        tree.refresh();
    }
}

/// Focuses the sidebar when a window move to the left ran into it.
pub(crate) fn enter(editor: &mut EditorState, services: &mut RuntimeServices) {
    if editor.take_side_panel_entry()
        && let Some(tree) = services.plugins.get_mut::<FileTree>()
    {
        tree.focus();
    }
}

/// Adds the file tree, as the box or sidebar that `config` asks for.
pub(crate) fn register_tree(
    config: &RuviConfig,
    root: &Path,
    float: FloatId,
    wake: file_tree::Wake,
    plugins: &mut PluginHost,
) {
    plugins.register(file_tree::plugin_spec(
        root.to_path_buf(),
        float,
        config.have_nerd_font,
        wake,
        Arc::new(crate::file_index::list_files),
    ));
    configure(config, plugins);
}

/// Takes `file_tree_layout` and `file_tree_width` from a saved config.
pub(crate) fn configure(config: &RuviConfig, plugins: &mut PluginHost) {
    let sidebar = config.file_tree_sidebar().filter(|_| config.file_tree);
    // The box is the tree's own default, so it can still load when it opens.
    if sidebar.is_some() {
        plugins.load(file_tree::PLUGIN_NAME);
    }
    if let Some(tree) = plugins.get_mut::<FileTree>() {
        tree.set_sidebar(sidebar);
    }
}

/// Handles a mouse event that the sidebar has a say in. `None` leaves it to
/// the rest of the editor; otherwise says whether to draw again.
pub(crate) fn mouse(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) -> Option<bool> {
    // A window over the tree, such as the picker, takes the mouse.
    let other = services.plugins.focused();
    if other.is_some_and(|name| name != file_tree::PLUGIN_NAME) {
        return None;
    }
    let focused = other.is_some();
    let tree = services.plugins.get_mut::<FileTree>()?;
    if tree.menu().is_some() {
        return None;
    }
    match tree.sidebar_mouse(mouse) {
        SidebarMouse::Taken => Some(true),
        SidebarMouse::Tree => {
            modal.exit_visual_on_focus_change();
            let term = (grid.width(), grid.height());
            let (changed, requests) =
                services
                    .plugins
                    .handle_mouse(mouse, editor, modal.registry(), term)?;
            apply_host_requests(requests, editor, modal, config, grid, services);
            Some(changed)
        }
        // The press goes on to what it was on.
        SidebarMouse::Left => None,
        // The wheel and the pointer over the code work while the tree has
        // the keys.
        SidebarMouse::Editor if focused && !matches!(mouse.kind, MouseKind::Down(_)) => {
            Some(handle_mouse_event(mouse, editor, modal, grid))
        }
        SidebarMouse::Editor => None,
    }
}
