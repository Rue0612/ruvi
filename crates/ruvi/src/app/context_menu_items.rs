//! What the menu offers on the text of a window and on a tab.

use ruvi_core::overlays::{MenuGroup, MenuItem};
use ruvi_modal::{CommandId, KeyScope, KeymapRegistry};

use crate::*;

/// What an item on the text does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextRun {
    /// What this key does in Vim. It has no command to bind in `[keymaps]`.
    Vim(char),
    /// A command, whose key is the user's.
    Command(&'static str),
}

/// What each item on the text does, in order, and the groups that show them.
pub(super) type TextItems = (Vec<TextRun>, Vec<MenuGroup>);

/// A group's name, and the label and action of each item.
type TextGroup = (Option<&'static str>, &'static [(&'static str, TextRun)]);

const PASTE: (&str, TextRun) = ("Paste", TextRun::Vim('p'));
const SELECTION: TextGroup = (
    None,
    &[
        ("Copy", TextRun::Vim('y')),
        ("Cut", TextRun::Vim('d')),
        PASTE,
    ],
);
const TEXT: TextGroup = (None, &[PASTE]);
/// Added where a language server may answer.
pub(super) const CODE: TextGroup = (
    Some("LSP"),
    &[
        ("Go to definition", TextRun::Command("lsp.definition")),
        ("References", TextRun::Command("lsp.references")),
        ("Rename", TextRun::Command("lsp.rename")),
        ("Code actions", TextRun::Command("lsp.code_action")),
        ("Documentation", TextRun::Command("lsp.hover")),
    ],
);
/// Shown while the user keeps it: `lsp.definition` has two keys.
const SHORT_DEFINITION: &str = "gd";

/// The key that does `run` in `scopes`, or nothing when the user's keys leave
/// it none.
fn key_of(run: TextRun, registry: &KeymapRegistry, scopes: &[KeyScope]) -> String {
    match run {
        TextRun::Vim(key) => {
            let taken = registry.resolve_exact(scopes, &[KeyPress::char(key)]);
            taken.map_or_else(|| key.to_string(), |_| String::new())
        }
        TextRun::Command(id) => {
            let action = Action::Custom(CommandId::new(id));
            let entries = scopes.iter().flat_map(|s| registry.entries_for_scope(s));
            // A scope before may have other plans for the same key.
            let mut keys = entries
                .filter(|entry| {
                    let does = registry.resolve_exact(scopes, entry.sequence.as_slice());
                    entry.action == action && does.as_ref() == Some(&action)
                })
                .map(|entry| entry.sequence.to_notation());
            let first = keys.next().unwrap_or_default();
            keys.find(|key| key == SHORT_DEFINITION).unwrap_or(first)
        }
    }
}

pub(super) fn text_items(
    of: &[TextGroup],
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
) -> TextItems {
    let runs = of.iter().flat_map(|(_, items)| items.iter());
    let runs = runs.map(|&(_, run)| run).collect();
    let groups = of.iter().map(|&(name, items)| {
        let items = items.iter();
        let items = items.map(|&(label, run)| MenuItem::new(label, key_of(run, registry, scopes)));
        MenuGroup::new(name, items.collect())
    });
    (runs, groups.collect())
}

/// Label and key of an action on a tab.
type Typed = (&'static str, &'static str);

/// A group's name and actions.
type Group = (Option<&'static str>, &'static [Typed]);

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

/// What the text of the active window offers in the mode of `modal`. `None`
/// in a plugin's view (chat, map, home), a scratch buffer with its own keys,
/// and in a mode that takes what is typed as text.
pub(super) fn text_groups(
    editor: &EditorState,
    modal: &ModalEngine,
    lsp: bool,
) -> Option<TextItems> {
    if editor.is_scratch(editor.active_buffer_id()) {
        return None;
    }
    let mode = modal.mode();
    let scopes = build_scope_context(editor).scopes_in_order(mode);
    let items = |of: &[TextGroup]| Some(text_items(of, modal.registry(), &scopes));
    if mode.is_visual() {
        return items(&[SELECTION]);
    }
    if mode != Mode::Normal {
        return None;
    }
    let buf = editor.active_buffer();
    let code = lsp
        && buf.path().is_some_and(|path| {
            buf.filetype().is_some() || ruvi_core::statusline::guess_filetype(path).is_some()
        });
    if code {
        items(&[TEXT, CODE])
    } else {
        items(&[TEXT])
    }
}
