//! The entries of a folder in the completion menu, while a path is typed.
//!
//! They take the place of what the servers offer: where a path is typed,
//! servers have little to say, and those that know paths would repeat them.

use std::path::{Path, PathBuf};

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::EditorState;
use ruvi_protocols::lsp::PositionEncoding;
use ruvi_protocols::lsp::completion::CompletionEntry;
use ruvi_protocols::lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemTextEdit, Range, TextEdit,
};
use ruvi_protocols::lsp::position::byte_to_position;

use super::menu::CompletionMenu;
use super::sync::LspSync;
use crate::path_completion::{PathEntry, TypedPath, typed_path};

/// Characters before the cursor where a path is looked for: the longest path
/// that Linux takes.
const LOOKBEHIND: usize = 4096;

/// What listing a folder led to.
pub(super) enum Listed {
    /// The menu is open.
    Shown,
    /// The folder is still being read.
    Waiting,
    /// Nothing in the folder can follow what is typed.
    Nothing,
}

impl LspSync {
    /// Opens the menu with what can follow `path`.
    pub(super) fn list_folder(&mut self, editor: &mut EditorState, path: &TypedPath) -> Listed {
        let icons = self.folders.icons;
        let Some(entries) = self.folders.entries(path) else {
            return Listed::Waiting;
        };
        let buffer = editor.active_buffer();
        let cursor = editor.cursor();
        let anchor = path_name_start(cursor, path);
        let encoding = PositionEncoding::Utf8;
        let at = byte_to_position(
            buffer.rope(),
            buffer.rope().char_to_byte(anchor.0),
            encoding,
        );
        let at = Range::new(at, at);
        let entries = entries.iter().map(|entry| menu_entry(entry, at)).collect();
        let id = editor.active_buffer_id();
        let mut menu = CompletionMenu::new(entries, encoding, false, anchor, id).of_folder(icons);
        menu.filter(&path.name);
        if menu.is_empty() {
            return Listed::Nothing;
        }
        let version = buffer.version();
        self.completion.last_asked = Some((id, version));
        self.completion.shown_for = Some((version, cursor));
        self.completion.menu = Some(menu);
        self.show_completion(editor);
        Listed::Shown
    }
}

/// The entry of the menu, which goes in at `at`.
fn menu_entry(entry: &PathEntry, at: Range) -> CompletionEntry {
    let (kind, label) = if entry.is_folder {
        (CompletionItemKind::Folder, format!("{}/", entry.name))
    } else {
        (CompletionItemKind::File, entry.name.clone())
    };
    let edit = TextEdit {
        range: at,
        new_text: label.clone(),
    };
    CompletionEntry {
        label: label.clone(),
        kind: Some(kind),
        detail: None,
        filter_text: entry.name.clone(),
        sort_text: String::new(),
        deprecated: false,
        item: CompletionItem {
            label,
            kind: Some(kind),
            text_edit: Some(CompletionItemTextEdit::TextEdit(edit)),
            ..CompletionItem::default()
        },
    }
}

/// Whether the entry selected in `menu` is a folder of a typed path.
pub(super) fn is_folder(menu: &CompletionMenu) -> bool {
    let selected = menu.selected().and_then(|entry| entry.kind);
    menu.is_of_folder() && selected == Some(CompletionItemKind::Folder)
}

/// The path that ends at the cursor.
pub(super) fn path_before(editor: &EditorState) -> Option<TypedPath> {
    let buffer = editor.active_buffer();
    let rope = buffer.rope();
    let cursor = editor.cursor().0.min(rope.len_chars());
    let line = rope.line_to_char(rope.char_to_line(cursor));
    let line = rope.slice(line.max(cursor.saturating_sub(LOOKBEHIND))..cursor);
    if !line.chars().any(|ch| ch == '/') {
        return None;
    }
    let folder = buffer.path().and_then(|path| path.parent());
    let folder = folder.map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    typed_path(&line.to_string(), &folder, &|name| std::env::var_os(name))
}

/// Where the name that `path` ends with starts, with the cursor after it.
pub(super) fn path_name_start(cursor: CharIdx, path: &TypedPath) -> CharIdx {
    CharIdx(cursor.0.saturating_sub(path.name.chars().count()))
}

#[cfg(test)]
#[path = "sync_paths_tests.rs"]
mod tests;
