//! Manifest command id formatting and conflict-checked key binding for external plugins.

use ruvi_core::packages::plugin_manifest::KeyDecl;
use ruvi_modal::{
    Action, CommandId, KeyScope, KeySequence, KeyTaken, ModalEngine, Mode, VisualKind,
};

/// Command ids of plugin commands start with this: `plugin.<name>.<Command>`.
pub const COMMAND_PREFIX: &str = "plugin.";

/// Binds one manifest key of `plugin`, in every scope its mode names, or in
/// none: a key that is not valid or already taken in any of them is refused.
pub(super) fn bind_key(modal: &mut ModalEngine, plugin: &str, key: &KeyDecl) -> Result<(), String> {
    let scopes: Vec<KeyScope> = match key.mode.as_str() {
        "n" => vec![KeyScope::Global(Mode::Normal)],
        "i" => vec![KeyScope::Global(Mode::Insert)],
        "x" => [VisualKind::Char, VisualKind::Line, VisualKind::Block]
            .into_iter()
            .map(|kind| KeyScope::Global(Mode::Visual(kind)))
            .collect(),
        _ => Vec::new(),
    };
    let seq = KeySequence::parse_with(&key.lhs, modal.registry().leaders())
        .ok()
        .filter(|seq| !seq.is_empty())
        .ok_or_else(|| format!("Plugin {plugin}: key `{}` is not valid", key.lhs))?;
    let action = Action::Custom(command_id(plugin, &key.command));
    for scope in &scopes {
        let taken = match modal.key_taken(scope, &seq, &action) {
            None => continue,
            Some(KeyTaken::Bound(existing)) if existing.as_slice() == seq.as_slice() => {
                "is already used".to_owned()
            }
            Some(KeyTaken::Bound(existing)) => {
                format!("overlaps `{}`", existing.to_notation())
            }
            Some(KeyTaken::BuiltIn) => "is a built-in key".to_owned(),
        };
        let mode = match key.mode.as_str() {
            "i" => "Insert",
            "x" => "Visual",
            _ => "Normal",
        };
        return Err(format!(
            "Plugin {plugin}: {mode} key `{}` {taken}; not bound (map it in [keymaps] to use it)",
            key.lhs
        ));
    }
    let desc = if key.desc.is_empty() {
        format!("{plugin}: {}", key.command)
    } else {
        key.desc.clone()
    };
    for scope in scopes {
        modal
            .registry_mut()
            .bind(scope, seq.clone(), action.clone(), desc.as_str());
    }
    Ok(())
}

/// The command id for `command` of `plugin`.
#[must_use]
pub fn command_id(plugin: &str, command: &str) -> CommandId {
    CommandId::new(format!("{COMMAND_PREFIX}{plugin}.{command}"))
}

/// Splits `plugin.<name>.<Command>` into its two parts.
#[must_use]
pub fn split_command_id(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(COMMAND_PREFIX)?.split_once('.')
}
