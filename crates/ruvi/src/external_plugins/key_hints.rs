//! The user's keys of a command, for the hints a plugin's tab shows.

use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{Action, KeyScope, KeymapRegistry, Mode};

/// Keys whose notation reads better as a word.
const KEY_NAMES: [(&str, &str); 5] = [
    ("<CR>", "Enter"),
    ("<BS>", "Backspace"),
    ("<Space>", "Space"),
    ("<Tab>", "Tab"),
    ("<Del>", "Del"),
];

/// What `<C-` of a key's notation reads as.
const CTRL: (&str, &str) = ("<C-", "Ctrl-");

/// The key `notation` of a plugin's window, as a person reads it.
pub(crate) fn key_name(notation: &str) -> &str {
    let named = |(key, _): &&(&str, &str)| key.eq_ignore_ascii_case(notation);
    KEY_NAMES
        .iter()
        .find(named)
        .map_or(notation, |&(_, name)| name)
}

/// [`key_name`], with `Ctrl-n` for `<C-n>` too.
pub(crate) fn spoken_key(notation: &str) -> String {
    let with_ctrl = notation.strip_prefix(CTRL.0);
    let letter = with_ctrl.and_then(|rest| rest.strip_suffix('>'));
    letter.map_or_else(
        || key_name(notation).to_owned(),
        |letter| format!("{}{letter}", CTRL.1),
    )
}

/// The key of each command of `ids` in Normal mode of `filetype`, as the
/// user set them. The default key of a command wins over its other keys; a
/// command with none is left out.
pub(crate) fn keys_of(
    registry: &KeymapRegistry,
    filetype: &str,
    defaults: &[DefaultBinding],
    ids: &[&str],
) -> Vec<String> {
    let scope = KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: filetype.into(),
    };
    keys_in(registry, &scope, defaults, ids)
}

/// Like [`keys_of`], for the keys of any `scope`.
pub(crate) fn keys_in(
    registry: &KeymapRegistry,
    scope: &KeyScope,
    defaults: &[DefaultBinding],
    ids: &[&str],
) -> Vec<String> {
    let entries = registry.entries_for_scope(scope);
    let key_of = |id: &&str| {
        let mut bound: Vec<String> = entries
            .iter()
            .filter(|e| matches!(&e.action, Action::Custom(c) if c.as_str() == *id))
            .map(|e| e.sequence.to_notation())
            .collect();
        let defaults = defaults.iter().filter(|k| k.action == *id);
        let mut kept = defaults.filter(|k| bound.iter().any(|b| b == k.keys));
        let first = kept.next().map(|k| k.keys.to_owned());
        first.or_else(|| bound.pop())
    };
    ids.iter().filter_map(key_of).collect()
}

#[cfg(test)]
mod tests {
    use super::spoken_key;

    #[test]
    fn a_key_reads_as_a_person_says_it() {
        assert_eq!(spoken_key("<C-n>"), "Ctrl-n");
        assert_eq!(spoken_key("<Tab>"), "Tab");
        assert_eq!(spoken_key("m"), "m");
    }
}
