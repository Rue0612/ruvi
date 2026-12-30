//! Read-only text views in a split: `:help` and `:messages`.

use crate::*;
use ruvi_core::file_lines::line_count;

/// Filetype of the `:messages` view; reopening `:messages` reuses its window.
pub(crate) const MESSAGES_FILETYPE: &str = "messages";
/// Name of the `:messages` view, where a file has its own.
const MESSAGES_NAME: &str = "Messages";
/// Filetype of the `:lspinfo` view; reopening `:lspinfo` reuses its window.
pub(crate) const LSP_INFO_FILETYPE: &str = "lspinfo";
/// Filetype of the `:plugins` view; reopening `:plugins` reuses its window.
pub(crate) const PLUGINS_FILETYPE: &str = "plugins";
/// Filetype of what `:!` printed; the next one reuses its window.
pub(crate) const PROGRAM_FILETYPE: &str = "program";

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
/// newest. Like Vim, an empty history shows nothing. Opening `:messages`
/// marks all pending unseen notices as seen.
pub(crate) fn open_messages(editor: &mut EditorState, modal: &mut ModalEngine, grid: &CellGrid) {
    modal.mark_messages_seen();
    if modal.message_history().len() == 0 {
        return;
    }
    let text = messages_text(modal);
    open_view(MESSAGES_NAME, &text, MESSAGES_FILETYPE, editor, grid);
    let rope = editor.active_buffer().rope();
    let newest = rope.line_to_char(line_count(rope).saturating_sub(1));
    editor.set_cursor(CharIdx(newest));
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
}

/// The history as text: one message per line (a multi-line message keeps its
/// lines), oldest first, each prefixed with its severity tag.
fn messages_text(modal: &ModalEngine) -> String {
    modal
        .message_history_entries()
        .map(|entry| format!("{} {}", entry.severity.tag(), entry.text))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `:messages` opens a read-only view of the history with severity tags,
    /// newest last, with the cursor on the newest; a second `:messages` reuses
    /// that window and resets the unseen count.
    #[test]
    fn open_messages_shows_the_history_newest_last() {
        let mut editor = EditorState::new();
        editor.open_text("text\n", None);
        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        modal.set_status_message(Some("first".to_owned()));
        modal.push_status_message("second".to_owned(), ruvi_modal::MessageSeverity::Warn);
        modal.push_status_message("third".to_owned(), ruvi_modal::MessageSeverity::Error);
        assert_eq!(modal.unseen_more_count(), 2);

        open_messages(&mut editor, &mut modal, &grid);
        assert_eq!(modal.unseen_more_count(), 0);
        let windows = editor.tabs()[&editor.active_tab_id()].len();
        let buf = editor.active_buffer();
        assert_eq!(
            buf.rope().to_string(),
            "[INFO] first\n[WARN] second\n[ERROR] third"
        );
        assert_eq!(buf.filetype(), Some(MESSAGES_FILETYPE));
        assert!(buf.readonly());
        assert_eq!(editor.tab_snapshots()[0].label, "Messages");
        assert_eq!(
            editor.cursor(),
            CharIdx("[INFO] first\n[WARN] second\n".len())
        );

        open_messages(&mut editor, &mut modal, &grid);
        assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), windows);
    }

    /// Like Vim, `:messages` with nothing recorded opens no window.
    #[test]
    fn open_messages_with_an_empty_history_opens_nothing() {
        let mut editor = EditorState::new();
        editor.open_text("text\n", None);
        let before = editor.active_buffer_id();
        open_messages(&mut editor, &mut ModalEngine::new(), &CellGrid::new(40, 10));
        assert_eq!(editor.active_buffer_id(), before);
    }
}
