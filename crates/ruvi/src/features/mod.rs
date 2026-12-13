//! Built-in UI plugins for Ruvi.

pub mod agents;
pub mod external_term;
pub mod file_tree;
pub mod packages;
pub mod picker;
pub mod plugin_views;
pub mod which_key;

pub use file_tree::{
    FileBadge, FileBadgeKind, FileBadgeProvider, FileRenameHook, FileTree, FileTreeOutcome,
    TrashBackend,
};
pub use which_key::WhichKey;
