//! The user's keys of a command, for the hints a plugin's tab shows.

use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{KeyScope, KeymapRegistry, Mode};

use crate::keymaps::key_hint_for_command;

/// The key of each command of `ids` in Normal mode of `filetype`, as the
/// user set them. The default key of a command wins over its other keys; a
/// command with none is left out.
pub(super) fn keys_of(
    registry: &KeymapRegistry,
    filetype: &str,
    defaults: &[DefaultBinding],
    ids: &[&str],
) -> Vec<String> {
    let scopes = [KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: filetype.into(),
    }];
    ids.iter()
        .filter_map(|&id| {
            let key = key_hint_for_command(registry, &scopes, defaults, None, id);
            (!key.is_empty()).then_some(key)
        })
        .collect()
}
