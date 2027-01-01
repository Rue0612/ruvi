//! What a plugin asks the host to do for it.

use std::path::PathBuf;

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::editor::{BufferId, TabId};
use ruvi_modal::Action;

use super::PendingTarget;

/// A change a plugin asks the host to make on its behalf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostRequest {
    /// Open this file in the active window.
    OpenFile(PathBuf),
    /// Open this file and put the cursor at a 0-based row and byte column.
    OpenFileAt {
        path: PathBuf,
        /// 0-based row.
        row: usize,
        /// 0-based byte column.
        col: usize,
    },
    /// Put the cursor on this line, when its buffer is still the active one.
    GoToLine {
        buffer: BufferId,
        /// 0-based row.
        row: usize,
        /// 0-based byte column.
        col: usize,
    },
    /// Go to this tab.
    GoToTab(TabId),
    /// Close this tab, asking first when unsaved changes would be lost.
    CloseTab {
        tab: TabId,
        /// Save its file first, without asking.
        save: bool,
    },
    /// Go to this thing that waits for the user, or to its card on the map.
    OpenPending {
        target: PendingTarget,
        /// Show it on its plugin's map.
        map: bool,
    },
    /// Open the file tree with this file selected.
    RevealInTree(PathBuf),
    /// Put this text in the unnamed register (and clipboard).
    Yank(String),
    /// Copy this text to the system's clipboard and say so. The user asked
    /// for it, whatever `clipboard` in `config.toml` says.
    Copy(String),
    /// Open `:help` at this tag.
    Help(String),
    /// Open the `:` command line holding this text.
    CommandLine(String),
    /// Use the theme of this name until Ruvi closes.
    UseTheme(String),
    /// Run this action, as its key would.
    Run(Action),
    /// Show this message on the command line.
    Message(String),
    /// Rename this path in the file tree, after asking the language servers
    /// what else changes.
    RenamePath {
        /// The path now.
        old_path: PathBuf,
        /// The path it is to have.
        new_path: PathBuf,
    },
    /// A path was renamed on disk: retarget open buffers and file watches.
    PathRenamed {
        /// Path before the rename.
        old_path: PathBuf,
        /// Path after the rename.
        new_path: PathBuf,
    },
    /// A path was removed from disk (moved to trash).
    PathRemoved(PathBuf),
    /// Put this breakpoint on a line, over the one there.
    SetBreakpoint {
        buffer: BufferId,
        /// 0-based row.
        row: usize,
        breakpoint: Breakpoint,
    },
    /// Apply this theme for the session, optionally persisting `theme = "<name>"` in `config.toml`.
    ApplyTheme {
        /// Theme name.
        name: String,
        /// Whether to persist `theme = "<name>"` in `config.toml`.
        save: bool,
    },
}
