//! The user's keys of a command, for the hints a plugin's tab shows.

use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{Action, KeyScope, KeymapRegistry, Mode};

/// The key of each command of `ids` in Normal mode of `filetype`, as the
/// user set them. The default key of a command wins over its other keys; a
/// command with none is left out.
pub(super) fn keys_of(
    registry: &KeymapRegistry,
    filetype: &str,
    defaults: &[DefaultBinding],
    ids: &[&str],
) -> Vec<String> {
    let entries = registry.entries_for_scope(&KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: filetype.into(),
    });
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
