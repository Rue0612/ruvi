//! What can go wrong in a command, as the user reads it.

use ruvi_core::io::IoError;
use ruvi_core::layout::LayoutError;
use ruvi_core::tx::TxError;
use thiserror::Error;

/// Errors produced by keymap parsing, command execution, or modal operations.
#[derive(Debug, Error)]
pub enum ModalError {
    /// Failed to parse a key notation string (e.g. unclosed `<...>` or unknown key name).
    #[error("invalid key notation: {0}")]
    InvalidKeyNotation(String),
    /// Unknown Ex command in Command mode.
    #[error("E492: Not an editor command: {0}")]
    UnknownCommand(String),
    /// Invalid or missing arguments for an Ex command.
    #[error("invalid command arguments: {0}")]
    InvalidCommandArgs(String),
    /// Refused to quit because one or more buffers have unsaved modifications.
    #[error("E37: No write since last change (add ! to override)")]
    DirtyBuffer,
    /// Refused to close the final remaining window (`E444`).
    #[error("E444: Cannot close last window")]
    CannotCloseLastWindow,
    /// Layout operation error.
    #[error("{0}")]
    Layout(#[from] LayoutError),
    /// Underlying transaction error while mutating a buffer.
    #[error(transparent)]
    Tx(#[from] TxError),
    /// Underlying file I/O error (e.g. `:w` failure).
    #[error(transparent)]
    Io(#[from] IoError),
    /// Error returned by a custom [`OperatorHook`](crate::OperatorHook).
    #[error("operator hook error: {0}")]
    HookError(String),
    /// Invalid register name (`E354`).
    #[error("E354: Invalid register name: '{0}'")]
    InvalidRegister(char),
    /// Macro recursion depth or step limit exceeded.
    #[error("macro execution limit exceeded")]
    MacroLimitExceeded,
    /// Quickfix or location list has no matching entry (`E42` / `E553`).
    #[error("E42: No Errors")]
    NoQuickfixEntry,
    /// Invalid regular expression in search or `:substitute`.
    #[error("invalid regex pattern: {0}")]
    InvalidRegex(String),
    /// Search pattern was not found in the buffer (`E486`).
    #[error("E486: Pattern not found: {0}")]
    PatternNotFound(String),
    /// Backward search hit the top of the buffer with `nowrapscan` (`E384`).
    #[error("E384: search hit TOP without match")]
    HitTop,
    /// Forward search hit the bottom of the buffer with `nowrapscan` (`E385`).
    #[error("E385: search hit BOTTOM without match")]
    HitBottom,
    /// No fold under the cursor (`E490`).
    #[error("E490: No fold found")]
    NoFoldFound,
    /// `:b` names no open file, or more than one; `gf` finds no file, `gx` no
    /// address, `:marks` no mark.
    #[error("{0}")]
    NoSuchFile(String),
    /// A program was refused, failed or was stopped.
    #[error("{0}")]
    Program(String),
    /// The user stopped a long command with `<C-c>`.
    #[error("Interrupted")]
    Interrupted,
}
