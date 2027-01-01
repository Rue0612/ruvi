//! What the menu offers on the text of a window and on a tab.

use ruvi_core::overlays::{MenuGroup, MenuItem};

use crate::*;

/// Label and keys of an editor action: taking it types the keys.
type Typed = (&'static str, &'static str);

/// A group's name and actions.
pub(super) type Group = (Option<&'static str>, &'static [Typed]);

const SELECTION: &[Group] = &[(None, &[("Copy", "y"), ("Cut", "d"), ("Paste", "p")])];
const TEXT: &[Group] = &[(None, &[("Paste", "p")])];
/// Added where a language server may answer.
pub(super) const CODE: &[Group] = &[(
    Some("LSP"),
    &[
        ("Go to definition", "gd"),
        ("References", "grr"),
        ("Rename", "grn"),
        ("Code actions", "gra"),
        ("Documentation", "K"),
    ],
)];

/// A tab's actions.
pub(super) const TAB: &[Group] = &[
    (None, &[("Go to tab", "<CR>")]),
    (None, &[("Save and close", "x"), ("Close", "d")]),
];

pub(super) fn groups(of: &[Group]) -> Vec<MenuGroup> {
    of.iter()
        .map(|&(name, items)| {
            let items = items
                .iter()
                .map(|&(label, keys)| MenuItem::new(label, keys))
                .collect();
            MenuGroup::new(name, items)
        })
        .collect()
}

/// What the text of the active window offers in `mode`. `None` in a plugin's
/// view (chat, map, home), a scratch buffer with its own keys, and in a mode
/// that takes what is typed as text.
pub(super) fn text_groups(editor: &EditorState, mode: Mode, lsp: bool) -> Option<Vec<MenuGroup>> {
    if editor.is_scratch(editor.active_buffer_id()) {
        return None;
    }
    if mode.is_visual() {
        return Some(groups(SELECTION));
    }
    if mode != Mode::Normal {
        return None;
    }
    let buf = editor.active_buffer();
    let code = lsp
        && buf.path().is_some_and(|path| {
            buf.filetype().is_some() || ruvi_core::statusline::guess_filetype(path).is_some()
        });
    let mut all = groups(TEXT);
    if code {
        all.extend(groups(CODE));
    }
    Some(all)
}
