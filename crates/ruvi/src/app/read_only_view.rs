//! Read-only text views in a split: `:help` and `:messages`.

use crate::*;

/// Filetype of the `:messages` view; reopening `:messages` reuses its window.
pub(crate) const MESSAGES_FILETYPE: &str = "messages";
/// Filetype of the `:LspInfo` view; reopening `:LspInfo` reuses its window.
pub(crate) const LSP_INFO_FILETYPE: &str = "lspinfo";
/// Filetype of the `:Plugins` view; reopening `:Plugins` reuses its window.
pub(crate) const PLUGINS_FILETYPE: &str = "plugins";

/// Shows `text` in a reusable read-only `filetype` split window and syncs the
/// viewport. `name` stands where a file name goes (the tab, the statusline).
/// Reopening the same `filetype` reuses its existing window.
pub(crate) fn open_view(
    name: &'static str,
    text: &str,
    filetype: &'static str,
    editor: &mut EditorState,
    grid: &CellGrid,
) {
    open(text, filetype, editor);
    let id = editor.active_buffer_id();
    editor.set_scratch(id);
    editor.set_unsaved_name(id, Some(CompactString::const_new(name)));
    editor.set_cursor(CharIdx(0));
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
}

/// Replaces the contents of any open read-only `filetype` buffer in place
/// without changing window focus or opening a new split.
///
/// Returns `true` when at least one open buffer was refreshed.
pub(crate) fn refresh_buffers(
    filetype: &'static str,
    text: &str,
    editor: &mut EditorState,
) -> bool {
    let buffer_ids: Vec<BufferId> = editor
        .tabs()
        .values()
        .flatten()
        .filter_map(|wid| editor.window(*wid).map(|w| w.buffer_id))
        .filter(|bid| {
            editor
                .buffer(*bid)
                .is_some_and(|b| b.filetype() == Some(filetype))
        })
        .collect();
    let mut refreshed = BTreeSet::new();
    for bid in buffer_ids {
        if refreshed.insert(bid) {
            editor.replace_buffer_text(bid, text);
        }
    }
    !refreshed.is_empty()
}

/// Replaces the contents of any open read-only `filetype` view in place
/// without changing window focus or opening a new split, and syncs viewports.
///
/// Returns `true` when at least one open buffer was refreshed.
pub(crate) fn refresh_view(
    filetype: &'static str,
    text: &str,
    editor: &mut EditorState,
    grid: &CellGrid,
) -> bool {
    let changed = refresh_buffers(filetype, text, editor);
    if changed && viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
    changed
}

pub(crate) fn open_help_topic(
    query: Option<&str>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    tree_float: Option<FloatId>,
) {
    if query.is_some_and(|q| {
        matches!(
            q.trim().to_ascii_lowercase().as_str(),
            "keymaps" | "mappings" | "keys-effective"
        )
    }) {
        let text = keymaps::describe(modal.registry(), tree_float);
        open_help_buffer(&text, "Effective keymaps (keymaps)", editor, modal);
        return;
    }
    let target = match help::resolve_help(query) {
        Ok(t) => t,
        Err(err_msg) => {
            modal.set_status_message(Some(err_msg));
            return;
        }
    };

    let topic = target.topic;
    open_help_buffer(
        topic.markdown,
        &format!("{} ({})", topic.title, topic.name),
        editor,
        modal,
    );
    if target.line > 0 {
        editor.set_cursor(CharIdx(target.char_offset()));
    }
}

/// Shows `text` in the help window (a read-only `help` buffer in a split).
pub(crate) fn open_help_buffer(
    text: &str,
    title: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
) {
    open(text, "help", editor);
    modal.set_status_message(Some(format!("Help: {title}")));
}

/// Shows `text` in a read-only `filetype` buffer: in the window that already
/// shows that filetype, else in a new window placed like help windows.
pub(crate) fn open(text: &str, filetype: &'static str, editor: &mut EditorState) {
    // Views in tabs are reused from any tab; views in splits only from this one (Vim help).
    let in_tabs = editor.window_placement().mode_for(WindowKind::Help) == WindowOpen::Tab;
    let candidates: Vec<WindowId> = if in_tabs {
        editor.tabs().values().flatten().copied().collect()
    } else {
        editor
            .tabs()
            .get(&editor.active_tab_id())
            .cloned()
            .unwrap_or_default()
    };
    let existing = candidates.into_iter().find(|wid| {
        editor
            .window(*wid)
            .and_then(|w| editor.buffer(w.buffer_id))
            .is_some_and(|b| b.filetype() == Some(filetype))
    });

    let replaced = if let Some(wid) = existing {
        editor.focus_window(wid);
        Some(editor.active_buffer_id())
    } else {
        editor.open_window(WindowKind::Help, SplitAxis::Horizontal, false);
        None
    };
    let buf_id = editor.open_text(text, None);
    if let Some(old) = replaced {
        editor.close_file(old);
    }
    if let Some(buf) = editor.buffer_mut(buf_id) {
        buf.set_readonly(true);
        buf.set_filetype(Some(CompactString::const_new(filetype)));
        buf.mark_saved();
    }
}

/// `:messages`: the message history, newest last, with the cursor on the
/// newest. Like Vim, an empty history shows nothing.
pub(crate) fn open_messages(editor: &mut EditorState, modal: &ModalEngine, grid: &CellGrid) {
    if modal.message_history().len() == 0 {
        return;
    }
    let text = messages_text(modal);
    open(&text, MESSAGES_FILETYPE, editor);
    let rope = editor.active_buffer().rope();
    let newest = rope.line_to_char(rope.len_lines().saturating_sub(1));
    editor.set_cursor(CharIdx(newest));
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
}

/// The history as text: one message per line (a multi-line message keeps its
/// lines), oldest first.
fn messages_text(modal: &ModalEngine) -> String {
    modal.message_history().collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `:messages` opens a read-only view of the history, newest last, with
    /// the cursor on the newest; a second `:messages` reuses that window.
    #[test]
    fn open_messages_shows_the_history_newest_last() {
        let mut editor = EditorState::new();
        editor.open_text("text\n", None);
        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        modal.set_status_message(Some("first".to_owned()));
        modal.set_status_message(Some("second".to_owned()));

        open_messages(&mut editor, &modal, &grid);
        let windows = editor.tabs()[&editor.active_tab_id()].len();
        let buf = editor.active_buffer();
        assert_eq!(buf.rope().to_string(), "first\nsecond");
        assert_eq!(buf.filetype(), Some(MESSAGES_FILETYPE));
        assert!(buf.readonly());
        assert_eq!(editor.cursor(), CharIdx("first\n".len()));

        open_messages(&mut editor, &modal, &grid);
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), windows);
    }

    /// Like Vim, `:messages` with nothing recorded opens no window.
    #[test]
    fn open_messages_with_an_empty_history_opens_nothing() {
        let mut editor = EditorState::new();
        editor.open_text("text\n", None);
        let before = editor.active_buffer_id();
        open_messages(&mut editor, &ModalEngine::new(), &CellGrid::new(40, 10));
        assert_eq!(editor.active_buffer_id(), before);
    }

    #[test]
    fn refresh_view_updates_open_split_without_stealing_focus() {
        let mut editor = EditorState::new();
        let code_buf = editor.open_text("fn main() {}\n", None);
        let code_win = editor.active_window_id();
        let grid = CellGrid::new(80, 24);

        // No split open yet: refresh does nothing and opens no window.
        assert!(!refresh_view(
            LSP_INFO_FILETYPE,
            "fresh\n",
            &mut editor,
            &grid
        ));
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), 1);
        assert_eq!(editor.active_window_id(), code_win);

        // Open `:LspInfo`, then focus back on the code window.
        open_view(
            "Language servers",
            "stale\n",
            LSP_INFO_FILETYPE,
            &mut editor,
            &grid,
        );
        let lsp_buf = editor.active_buffer_id();
        assert!(editor.focus_window(code_win));
        assert_eq!(editor.active_buffer_id(), code_buf);
        let windows_before = editor.tabs()[&editor.active_tab_id()].len();

        // Refreshing updates the `:LspInfo` buffer in place while keeping focus on `code_win`.
        assert!(refresh_view(
            LSP_INFO_FILETYPE,
            "updated\n",
            &mut editor,
            &grid
        ));
        assert_eq!(editor.active_window_id(), code_win);
        assert_eq!(editor.active_buffer_id(), code_buf);
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), windows_before);
        let refreshed = editor.buffer(lsp_buf).unwrap();
        assert_eq!(refreshed.rope().to_string(), "updated\n");
        assert!(refreshed.readonly());
        assert_eq!(refreshed.filetype(), Some(LSP_INFO_FILETYPE));
        assert_eq!(editor.unsaved_name(lsp_buf), Some("Language servers"));
    }
}
