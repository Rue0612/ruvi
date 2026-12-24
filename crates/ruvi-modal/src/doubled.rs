//! A filetype key that doubles an operator, as `yy` in a chat: its first key
//! waits for the second, as the operator would. Timing out would leave a slow
//! second key to the operator, which acts on the buffer's line.

use super::*;

impl ModalEngine {
    /// Whether the one pending key starts such a doubled binding.
    pub(crate) fn doubled(&self) -> bool {
        let &[first] = self.pending_keys.as_slice() else {
            return false;
        };
        let Some(ctx) = &self.last_scope_ctx else {
            return false;
        };
        let local: Vec<KeyScope> = ctx
            .scopes_in_order(self.mode)
            .into_iter()
            .filter(|scope| matches!(scope, KeyScope::ModeFiletype { .. }))
            .collect();
        self.mode == Mode::Normal
            && self
                .registry
                .resolve_exact(&local, &[first, first])
                .is_some()
    }
}

#[cfg(test)]
#[path = "doubled_tests.rs"]
mod tests;
