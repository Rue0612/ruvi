//! Built-in features of Ruvi: the file tree, the picker, which-key, the
//! package manager UI and the external terminal launcher.
//!
//! These are core, compiled into the binary and configured in `config.toml`
//! (ARCHITECTURE.md, "Core vs. plugins"). They hook into the editor through
//! the in-process lifecycle trait in [`crate::plugin`], which is wiring only.
//! Real plugins run outside the binary; the editor side of those lives in
//! [`crate::external_plugins`].

pub mod external_term;
pub mod file_tree;
pub mod packages;
pub mod picker;
pub mod which_key;

#[cfg(test)]
mod scrolloff_tests;
#[cfg(test)]
mod tab_root_tests;

pub use file_tree::{
    FileBadge, FileBadgeKind, FileBadgeProvider, FileRenameHook, FileTree, FileTreeOutcome,
    TrashBackend,
};
pub use which_key::WhichKey;
