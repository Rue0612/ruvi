//! Registers, yanks and deletes into them, and the system clipboard link.

use super::*;

impl EditorState {
    /// Returns a shared reference to the editor's [`RegisterStore`].
    #[must_use]
    pub const fn registers(&self) -> &RegisterStore {
        &self.registers
    }

    /// Returns a mutable reference to the editor's [`RegisterStore`].
    pub const fn registers_mut(&mut self) -> &mut RegisterStore {
        &mut self.registers
    }

    /// Returns simultaneous mutable references to [`RegisterStore`] and [`Clipboard`].
    pub fn registers_and_clipboard(&mut self) -> (&mut RegisterStore, &mut dyn Clipboard) {
        (&mut self.registers, &mut *self.clipboard)
    }

    /// Enables or disables `unnamedplus` synchronization with the system clipboard.
    pub const fn set_unnamedplus(&mut self, enabled: bool) {
        self.registers.set_unnamedplus(enabled);
    }

    /// Builds a [`RegisterReadContext`] populated with current/alternate file names
    /// and caller-supplied modal register metadata.
    #[must_use]
    pub fn register_read_context<'a>(
        &'a self,
        last_search: Option<&'a str>,
        last_ex: Option<&'a str>,
        last_inserted: Option<&'a str>,
    ) -> RegisterReadContext<'a> {
        let current_file = self.active_buffer().path().and_then(|p| p.to_str());
        let alternate_file = self
            .active_window()
            .alternate_buffer
            .and_then(|id| self.buffers.get(&id))
            .and_then(|b| b.path())
            .and_then(|p| p.to_str());
        RegisterReadContext {
            current_file,
            alternate_file,
            last_search,
            last_ex,
            last_inserted,
        }
    }

    /// Writes a yank entry to [`RegisterStore`], syncing clipboard if configured.
    pub fn yank_to_register(&mut self, explicit: Option<RegisterName>, entry: RegisterEntry) {
        self.last_yank = Some(YankEvent {
            operator: YankOperator::Yank,
            register: explicit,
            entry: entry.clone(),
        });
        self.registers
            .write_yank(explicit, entry, &mut *self.clipboard);
    }

    /// Takes the last yank or delete written to a register since the previous
    /// call (for `TextYankPost`).
    pub fn take_yank_event(&mut self) -> Option<YankEvent> {
        self.last_yank.take()
    }

    /// Writes a delete/change entry to [`RegisterStore`], syncing clipboard if configured.
    pub fn delete_to_register(
        &mut self,
        explicit: Option<RegisterName>,
        entry: RegisterEntry,
        is_linewise_or_multiline: bool,
    ) {
        self.last_yank = Some(YankEvent {
            operator: YankOperator::Delete,
            register: explicit,
            entry: entry.clone(),
        });
        self.registers.write_delete(
            explicit,
            entry,
            is_linewise_or_multiline,
            &mut *self.clipboard,
        );
    }

    /// Reads a register entry, consulting the system clipboard when appropriate.
    pub fn read_register(
        &mut self,
        name: RegisterName,
        ctx: &RegisterReadContext<'_>,
    ) -> Option<RegisterEntry> {
        self.registers.read(name, &mut *self.clipboard, ctx)
    }

    /// Reads a register entry using automatically populated current/alternate file names
    /// from the editor alongside caller-supplied modal register metadata.
    pub fn read_register_with(
        &mut self,
        name: RegisterName,
        last_search: Option<&str>,
        last_ex: Option<&str>,
        last_inserted: Option<&str>,
    ) -> Option<RegisterEntry> {
        let current_file = self
            .buffers
            .get(&self.windows[&self.active_window].buffer_id)
            .and_then(|b| b.path())
            .and_then(|p| p.to_str());
        let alternate_file = self
            .windows
            .get(&self.active_window)
            .and_then(|w| w.alternate_buffer)
            .and_then(|id| self.buffers.get(&id))
            .and_then(|b| b.path())
            .and_then(|p| p.to_str());
        let ctx = RegisterReadContext {
            current_file,
            alternate_file,
            last_search,
            last_ex,
            last_inserted,
        };
        self.registers.read(name, &mut *self.clipboard, &ctx)
    }
}
