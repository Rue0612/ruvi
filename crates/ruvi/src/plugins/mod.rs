//! Built-in UI plugins for Ruvi.

pub mod file_tree;

pub use file_tree::{
    FileBadge, FileBadgeKind, FileBadgeProvider, FileRenameHook, FileTree, FileTreeOutcome,
    TrashBackend,
};
