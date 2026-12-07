//! Typed modal editing modes, actions, errors, and extensible operator hooks.

use compact_str::CompactString;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io::IoError;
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
    /// Underlying transaction error while mutating a buffer.
    #[error("transaction failed: {0}")]
    Tx(#[from] TxError),
    /// Underlying file I/O error (e.g. `:w` failure).
    #[error("I/O error: {0}")]
    Io(#[from] IoError),
    /// Error returned by a custom [`OperatorHook`].
    #[error("operator hook error: {0}")]
    HookError(String),
}

/// Visual selection sub-mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisualKind {
    /// Character-wise visual selection (`v`).
    Char,
    /// Line-wise visual selection (`V`).
    Line,
    /// Block-wise visual selection (`<C-v>`).
    Block,
}

/// Active modal editing state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Default navigation and command dispatch mode.
    #[default]
    Normal,
    /// Direct text insertion mode.
    Insert,
    /// Ex (`:`) or search command-line mode.
    Command,
    /// Visual selection mode.
    Visual(VisualKind),
    /// Waiting for a motion or text object after an operator (e.g. `d`, `c`, `y`).
    OperatorPending,
    /// Snippet / completion selection mode.
    Select,
}

impl Mode {
    /// Returns the human-readable statusline label for this mode.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Command => "COMMAND",
            Self::Visual(VisualKind::Char) => "VISUAL",
            Self::Visual(VisualKind::Line) => "V-LINE",
            Self::Visual(VisualKind::Block) => "V-BLOCK",
            Self::OperatorPending => "O-PENDING",
            Self::Select => "SELECT",
        }
    }

    /// Returns `true` if the mode is any [`Mode::Visual`] variant.
    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Visual(_))
    }
}

/// Identifier for a host-handled custom command bound in [`crate::scopes::KeymapRegistry`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub CompactString);

impl CommandId {
    /// Creates a new [`CommandId`].
    #[must_use]
    pub fn new(id: impl Into<CompactString>) -> Self {
        Self(id.into())
    }

    /// Returns the command identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Identifier for an extensible [`OperatorHook`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperatorHookId(pub CompactString);

impl OperatorHookId {
    /// Creates a new [`OperatorHookId`].
    #[must_use]
    pub fn new(id: impl Into<CompactString>) -> Self {
        Self(id.into())
    }

    /// Returns the operator hook identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Target insertion placement when entering Insert mode from Normal mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsertPos {
    /// Insert before the cursor (`i`).
    Before,
    /// Append after the cursor (`a`).
    After,
    /// Insert at the first non-blank character of the current line (`I`).
    LineStart,
    /// Append at the end of the current line (`A`).
    LineEnd,
    /// Open a new line below the current line (`o`).
    NewLineBelow,
    /// Open a new line above the current line (`O`).
    NewLineAbove,
}

/// Cardinal direction for window focus navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Focus the split to the left.
    Left,
    /// Focus the split below.
    Down,
    /// Focus the split above.
    Up,
    /// Focus the split to the right.
    Right,
}

/// Typed editor actions dispatched by [`crate::ModalEngine`] and [`crate::scopes::KeymapRegistry`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    // --- Motions ---
    /// Move cursor left by `count` characters within the current line (`h`).
    MoveLeft(usize),
    /// Move cursor down by `count` logical lines (`j`).
    MoveDown(usize),
    /// Move cursor up by `count` logical lines (`k`).
    MoveUp(usize),
    /// Move cursor right by `count` characters within the current line (`l`).
    MoveRight(usize),
    /// Move forward `count` words (`w`).
    WordForward(usize),
    /// Move backward `count` words (`b`).
    WordBack(usize),
    /// Move forward to the end of `count` words (`e`).
    WordEnd(usize),
    /// Move to column `0` of the current line (`0`).
    LineStart,
    /// Move to the first non-blank character of the current line (`^`).
    FirstNonBlank,
    /// Move to the end of the current (or `count`-th) line (`$`).
    LineEnd(usize),
    /// Jump to buffer start or 1-based line `n` (`gg` / `[count]gg`).
    BufferStart(Option<usize>),
    /// Jump to buffer end or 1-based line `n` (`G` / `[count]G`).
    BufferEnd(Option<usize>),

    // --- Mode & Editing ---
    /// Transition from Normal mode to Insert mode at the given [`InsertPos`].
    EnterInsert(InsertPos),
    /// Exit Insert mode back to Normal mode (`<Esc>`).
    ExitInsert,
    /// Insert a single character at the cursor in Insert mode.
    InsertChar(char),
    /// Atomically insert pasted text at the cursor in Insert mode.
    InsertPaste(String),
    /// Delete one character (or `smarttab` indent / join line) before the cursor (`<BS>`).
    Backspace,
    /// Split the current line at the cursor with `autoindent` (`<CR>`).
    Newline,
    /// Delete `count` characters under/after the cursor on the current line (`x`).
    DeleteCharUnderCursor(usize),
    /// Clear active search highlighting (`<Esc>` / `:noh`).
    ClearSearchHighlight,

    // --- Command / Ex / Lifecycle ---
    /// Enter Ex Command mode (`:`).
    EnterCommand,
    /// Append a character to the Command-mode input buffer.
    CommandInput(char),
    /// Delete the character before the Command-mode cursor (`<BS>`).
    CommandBackspace,
    /// Submit and execute the Command-mode input buffer (`<CR>`).
    SubmitCommand,
    /// Cancel Command mode and return to Normal mode (`<Esc>`).
    CancelCommand,
    /// Quit cleanly if no buffers are dirty (`:q`).
    Quit,
    /// Force quit discarding unsaved changes (`:q!`).
    ForceQuit,
    /// Write the active buffer to its bound path or an explicit path (`:w [path]`).
    Write(Option<String>),
    /// Write the active buffer and quit (`:wq`).
    WriteQuit,
    /// Abort and quit immediately with exit code `1` even when dirty (`:cq`).
    CQuit,
    /// Toggle line wrapping in the active window (`<leader>uw`).
    ToggleWrap,
    /// Focus an adjacent split window (`<C-Left/Down/Up/Right>`).
    FocusWindow(Direction),
    /// Suspend the terminal process (`<C-z>` / `SIGTSTP`).
    Suspend,
    /// Explicit no-op action.
    NoOp,

    // --- Extensibility ---
    /// Plugin- or host-defined command identifier.
    Custom(CommandId),
    /// Plugin- or host-defined operator hook identifier.
    OperatorHook(OperatorHookId),
}

/// Execution context passed to an [`OperatorHook`].
pub struct OperatorContext<'a> {
    /// Mutable handle to the headless editor state.
    pub editor: &'a mut EditorState,
    /// Target buffer identifier.
    pub buffer_id: BufferId,
    /// Optional inclusive-start, exclusive-end character range `[start, end)` to operate on.
    pub range: Option<(CharIdx, CharIdx)>,
    /// Numeric count prefix supplied by the user (defaults to `1`).
    pub count: usize,
    /// Optional named register prefix (`"a`..`"z`).
    pub register: Option<char>,
}

/// Extensible operator hook interface for plugins such as `mini.surround` (`sa`/`sd`/`sr`)
/// or AI diff operators (`go`/`goo`).
pub trait OperatorHook: Send + Sync {
    /// Returns the unique [`OperatorHookId`] identifying this hook.
    fn id(&self) -> &OperatorHookId;

    /// Executes the operator against the supplied [`OperatorContext`].
    fn execute(&self, ctx: &mut OperatorContext<'_>) -> Result<(), ModalError>;
}
