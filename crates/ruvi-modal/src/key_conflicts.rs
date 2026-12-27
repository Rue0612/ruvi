//! Whether a key is still free, so a plugin can take it without changing
//! what a key already does (`:help plugin-keys`).
//!
//! A key is taken when typing it today already does something: a binding in
//! the registry (a default, the user's `[keymaps]` or an earlier plugin) is
//! the key, starts with it or is a start of it, or a built-in Vim key is the
//! key or a start of it. A plugin that took such a key would replace it or
//! make it wait for `timeoutlen`.

use crate::actions::Action;
use crate::scopes::{KeyPress, KeyScope, KeySequence, ScopeContext};
use crate::{BufferId, ModalEngine, Mode};

/// Buffer id of the throwaway engine that tries the built-in keys; no buffer
/// is read.
const PROBE_BUFFER: BufferId = BufferId(1);

/// Why a key cannot be given to a plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyTaken {
    /// This binding is the key, starts with it or is a start of it.
    Bound(KeySequence),
    /// The key, or a start of it, is a built-in Vim key.
    BuiltIn,
}

impl ModalEngine {
    /// Whether binding `seq` to `action` in `scope` would change what a key
    /// does now. `None` means the key is free (or already bound to `action`).
    #[must_use]
    pub fn key_taken(
        &self,
        scope: &KeyScope,
        seq: &KeySequence,
        action: &Action,
    ) -> Option<KeyTaken> {
        if seq.is_empty() {
            return None;
        }
        if let Some(entry) = self.registry.overlapping_entry(scope, seq.as_slice()) {
            let same = entry.sequence.as_slice()
                == KeySequence::from_presses(seq.0.clone()).as_slice()
                && entry.action == *action;
            return (!same).then_some(KeyTaken::Bound(entry.sequence));
        }
        let mode = match scope {
            KeyScope::Global(mode) | KeyScope::ModeFiletype { mode, .. } => *mode,
            KeyScope::Popup(_) | KeyScope::Buffer(_) => return None,
        };
        self.builtin_taken(scope, mode, seq.as_slice())
            .then_some(KeyTaken::BuiltIn)
    }

    /// Types `seq` into an engine with no bindings, in `mode`, and reports
    /// whether a built-in key is `seq` or a start of it. A built-in key that
    /// is only a start of `seq` is not counted when `scope` already waits
    /// after it (`<Space>` is a motion, but `<leader>` keys already wait).
    fn builtin_taken(&self, scope: &KeyScope, mode: Mode, seq: &[KeyPress]) -> bool {
        let mut probe = Self::without_default_keys(self.registry.leaders());
        probe.mode = mode;
        probe.grammar.surround = self.grammar.surround;
        probe.grammar.ai_textobjects = self.grammar.ai_textobjects;
        let ctx = ScopeContext::new(PROBE_BUFFER);
        for (typed, &key) in seq.iter().enumerate() {
            let actions = probe.handle_key(key, &ctx);
            let last = typed + 1 == seq.len();
            let done =
                !actions.is_empty() || (probe.mode != mode && probe.mode != Mode::OperatorPending);
            if done {
                return last || !self.registry.has_longer(scope, &seq[..=typed]);
            }
            if !probe.waits_for_key() {
                // No built-in key starts like this.
                return false;
            }
            if last {
                // `seq` is a start of built-in keys (`d`, `g`, `z`).
                return true;
            }
        }
        false
    }

    /// Whether the engine holds a started key: pending keys, a count, an
    /// operator, a register or a key that waits for its argument.
    #[must_use]
    pub fn waits_for_key(&self) -> bool {
        !self.pending_keys.is_empty()
            || self.count.is_some()
            || self.mode == Mode::OperatorPending
            || self.grammar.literal_arg.is_some()
            || self.grammar.pending_op.is_some()
            || self.grammar.pending_register.is_some()
            || self.grammar.surround_add.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VisualKind;
    use crate::actions::CommandId;
    use crate::scopes::Leaders;

    fn plugin_action() -> Action {
        Action::Custom(CommandId::new("plugin.demo.Run"))
    }

    fn taken(engine: &ModalEngine, mode: Mode, keys: &str) -> Option<KeyTaken> {
        let seq = KeySequence::parse_with(keys, engine.registry().leaders()).unwrap();
        engine.key_taken(&KeyScope::Global(mode), &seq, &plugin_action())
    }

    /// Single built-in Normal keys and Ex: a plugin must not replace them.
    #[test]
    fn builtin_normal_keys_are_taken() {
        let engine = ModalEngine::new();
        for keys in [
            "u", ":", "i", "x", "p", "dd", "yy", "gg", "zz", "<C-w>v", "<C-r>",
        ] {
            assert_eq!(
                taken(&engine, Mode::Normal, keys),
                Some(KeyTaken::BuiltIn),
                "{keys} is a built-in key"
            );
        }
    }

    /// Starts of built-in keys: binding them would break every key after them.
    #[test]
    fn starts_of_builtin_keys_are_taken() {
        let engine = ModalEngine::new();
        for keys in ["d", "g", "z", "f", "\"", "q", "2"] {
            assert_eq!(
                taken(&engine, Mode::Normal, keys),
                Some(KeyTaken::BuiltIn),
                "{keys} starts built-in keys"
            );
        }
    }

    /// A key that only starts with a one-key built-in (`x`) would make that
    /// key wait for `timeoutlen`.
    #[test]
    fn keys_that_delay_a_builtin_key_are_taken() {
        let engine = ModalEngine::new();
        assert_eq!(taken(&engine, Mode::Normal, "xq"), Some(KeyTaken::BuiltIn));
    }

    /// Keys nobody uses are free: function keys and unused `<leader>` keys
    /// (`<Space>` is a motion, but the leader already waits for more keys).
    #[test]
    fn unused_keys_are_free() {
        let engine = ModalEngine::new();
        for keys in ["<F5>", "<leader>jq", "<leader>yk"] {
            assert_eq!(taken(&engine, Mode::Normal, keys), None, "{keys} is free");
        }
    }

    /// A default binding (or one from `[keymaps]`) is the key, starts it or
    /// is started by it.
    #[test]
    fn registry_keys_are_taken_both_ways() {
        let mut engine = ModalEngine::new();
        engine
            .registry_mut()
            .bind_notation(
                KeyScope::Global(Mode::Normal),
                "<leader>jj",
                Action::NoOp,
                "Disabled",
            )
            .unwrap();
        let leader = engine.registry().leaders();
        let lhs = KeySequence::parse_with("<leader>jj", leader).unwrap();
        for keys in ["<leader>jj", "<leader>j", "<leader>jjx"] {
            assert_eq!(
                taken(&engine, Mode::Normal, keys),
                Some(KeyTaken::Bound(lhs.clone())),
                "{keys} overlaps <leader>jj"
            );
        }
    }

    /// Binding a key again to the action it already has changes nothing.
    #[test]
    fn same_binding_is_not_a_conflict() {
        let mut engine = ModalEngine::new();
        let scope = KeyScope::Global(Mode::Normal);
        engine
            .registry_mut()
            .bind_notation(scope.clone(), "<leader>jj", plugin_action(), "Run")
            .unwrap();
        assert_eq!(taken(&engine, Mode::Normal, "<leader>jj"), None);
    }

    /// In Insert mode every printable key types itself, so a plugin key that
    /// starts with one (`jk`) would delay typing.
    #[test]
    fn insert_typing_keys_are_taken() {
        let engine = ModalEngine::new();
        for keys in ["a", "jk", "<Esc>", "<CR>", "<BS>"] {
            assert_eq!(
                taken(&engine, Mode::Insert, keys),
                Some(KeyTaken::BuiltIn),
                "{keys} types or edits in Insert mode"
            );
        }
        assert_eq!(taken(&engine, Mode::Insert, "<F5>"), None);
    }

    /// Visual-mode operators are built in too.
    #[test]
    fn builtin_visual_keys_are_taken() {
        let engine = ModalEngine::with_leaders(Leaders::DEFAULT);
        let mode = Mode::Visual(VisualKind::Char);
        for keys in ["d", "y", "o"] {
            assert_eq!(
                taken(&engine, mode, keys),
                Some(KeyTaken::BuiltIn),
                "{keys}"
            );
        }
    }
}
