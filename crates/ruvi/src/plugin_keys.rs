//! Which plugin has the keys, and what it is given.

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyPress, KeymapRegistry};

use super::{HostRequest, Plugin, PluginContext, PluginHost};

impl PluginHost {
    /// `true` while a loaded plugin captures input.
    #[must_use]
    pub fn has_focus(&self) -> bool {
        self.focused_index().is_some()
    }

    /// `true` when the focused plugin [`Plugin::keeps_cursor`].
    #[must_use]
    pub fn keeps_cursor(&self) -> bool {
        let focused = self
            .focused_index()
            .and_then(|idx| self.slots[idx].plugin());
        focused.is_some_and(Plugin::keeps_cursor)
    }

    /// The name of the plugin that [`Self::handle_key`] gives the keys to.
    #[must_use]
    pub fn focused(&self) -> Option<&'static str> {
        self.slots[self.focused_index()?].plugin().map(Plugin::name)
    }

    pub(super) fn focused_index(&self) -> Option<usize> {
        self.slots
            .iter()
            .rposition(|s| s.plugin().is_some_and(Plugin::has_focus))
    }

    /// Takes the keys from every plugin that has them, for the `:` command
    /// line. Returns `false` when one keeps them.
    pub fn release_keys(&mut self) -> bool {
        for idx in (0..self.slots.len()).rev() {
            let focused = self.slots[idx].plugin().is_some_and(Plugin::has_focus);
            if focused && !self.slots[idx].load().release_keys() {
                return false;
            }
        }
        true
    }

    /// Sends `key` to the focused plugin. Returns `None` when none has focus.
    pub fn handle_key(
        &mut self,
        key: KeyPress,
        editor: &EditorState,
        registry: &KeymapRegistry,
        term_size: (u16, u16),
    ) -> Option<Vec<HostRequest>> {
        let idx = self.focused_index()?;
        let mut requests = Vec::new();
        let mut cx = PluginContext {
            editor,
            registry,
            term_size,
            tab_root: self.tab_root.as_deref(),
            requests: &mut requests,
        };
        self.slots[idx].load().handle_key(key, &mut cx);
        Some(requests)
    }

    /// Gives pasted `text` to the focused plugin. Returns whether it took it.
    pub fn handle_paste(&mut self, text: &str) -> bool {
        let idx = self.focused_index();
        idx.is_some_and(|idx| self.slots[idx].load().handle_paste(text))
    }
}
