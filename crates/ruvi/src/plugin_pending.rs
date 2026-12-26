//! What the pending list leads to.

use ruvi_core::editor::TabId;

/// What an item of the pending list leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingTarget {
    /// A block of an open chat.
    Block {
        /// The chat's tab.
        tab: TabId,
        /// The block's id.
        block: u64,
    },
    /// Something only its plugin can open.
    Item {
        /// Whose item it is.
        plugin: String,
        /// The plugin's id for it.
        id: String,
    },
}
