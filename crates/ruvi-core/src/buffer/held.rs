//! Text that only the user's own save may write (decision 0157).

use super::Buffer;
use crate::tx::TxOrigin;

impl Buffer {
    /// Whether the unsaved changes are not all the user's: a plugin made some,
    /// they come from a recovery copy, or undoing went past what someone else
    /// wrote to the file. Ruvi then never saves the file by itself.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.held && self.is_dirty()
    }

    /// Keeps Ruvi from saving the changes made so far by itself, until the
    /// user saves them.
    pub const fn hold(&mut self) {
        self.held = true;
    }

    /// Notes that a change of `origin` is about to be made, undone or redone.
    pub(super) fn note_origin(&mut self, origin: TxOrigin) {
        self.held = self.is_held() || origin == TxOrigin::External;
    }
}
