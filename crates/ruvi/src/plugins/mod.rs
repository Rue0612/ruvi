//! Built-in UI plugins for Ruvi.

pub mod file_tree;
pub mod which_key;

pub use file_tree::{
    FileBadge, FileBadgeKind, FileBadgeProvider, FileRenameHook, FileTree, FileTreeOutcome,
    TrashBackend,
};
pub use which_key::WhichKey;
