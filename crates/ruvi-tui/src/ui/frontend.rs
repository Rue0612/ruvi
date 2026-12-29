//! Terminal-agnostic input events and [`Frontend`] rendering trait.
//!
//! Decouples `ruvi-tui::ui` (and future GUI targets) from the terminal library.

use std::ops::{BitOr, BitOrAssign};
use std::time::Duration;

use thiserror::Error;

use crate::ui::grid::CellGrid;

/// Errors returned by [`Frontend`] implementations and terminal helpers.
#[derive(Debug, Error)]
pub enum UiError {
    /// Underlying operating system or terminal I/O failure.
    #[error("terminal I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Controlling terminal (`/dev/tty`) could not be opened or initialized.
    #[error("terminal unavailable: {0}")]
    TerminalUnavailable(String),
    /// Any other UI backend error.
    #[error("UI error: {0}")]
    Other(String),
}

/// Bitmask of keyboard modifier keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    /// No modifiers pressed.
    pub const NONE: Self = Self(0);
    /// Shift modifier.
    pub const SHIFT: Self = Self(1 << 0);
    /// Control modifier.
    pub const CONTROL: Self = Self(1 << 1);
    /// Alt / Option modifier.
    pub const ALT: Self = Self(1 << 2);
    /// Super / Command / Windows modifier.
    pub const SUPER: Self = Self(1 << 3);
    /// Hyper modifier.
    pub const HYPER: Self = Self(1 << 4);
    /// Meta modifier.
    pub const META: Self = Self(1 << 5);

    /// Returns `true` if no modifiers are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if all bits in `other` are set in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the union of `self` and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Sets all bits in `other`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl BitOr for KeyModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for KeyModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

/// Terminal-agnostic key code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// Backspace key.
    Backspace,
    /// Enter / Return key.
    Enter,
    /// Left arrow key.
    Left,
    /// Right arrow key.
    Right,
    /// Up arrow key.
    Up,
    /// Down arrow key.
    Down,
    /// Home key.
    Home,
    /// End key.
    End,
    /// Page Up key.
    PageUp,
    /// Page Down key.
    PageDown,
    /// Tab key.
    Tab,
    /// Shift+Tab (`BackTab`) key.
    BackTab,
    /// Delete key.
    Delete,
    /// Insert key.
    Insert,
    /// Function key (`F1`–`F35`).
    F(u8),
    /// Unicode scalar character.
    Char(char),
    /// Null key (`Ctrl+Space` / `NUL`).
    Null,
    /// Escape key.
    Esc,
    /// Caps Lock key.
    CapsLock,
    /// Scroll Lock key.
    ScrollLock,
    /// Num Lock key.
    NumLock,
    /// Print Screen key.
    PrintScreen,
    /// Pause / Break key.
    Pause,
    /// Menu / Application key.
    Menu,
    /// Keypad Begin key.
    KeypadBegin,
}

/// Keyboard event transition kind (from Kitty keyboard protocol).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyEventKind {
    /// Key pressed down.
    #[default]
    Press,
    /// Key held down (auto-repeat).
    Repeat,
    /// Key released.
    Release,
}

/// Terminal-agnostic keyboard event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    /// Key code.
    pub code: KeyCode,
    /// Active modifier keys.
    pub modifiers: KeyModifiers,
    /// Event transition kind.
    pub kind: KeyEventKind,
}

impl KeyEvent {
    /// Creates a new [`KeyEvent`] with [`KeyEventKind::Press`].
    #[must_use]
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self {
            code,
            modifiers,
            kind: KeyEventKind::Press,
        }
    }
}

/// Mouse button identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Primary (left) button.
    Left,
    /// Secondary (right) button.
    Right,
    /// Middle button.
    Middle,
}

/// Mouse action kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseKind {
    /// Mouse button pressed.
    Down(MouseButton),
    /// Mouse button released.
    Up(MouseButton),
    /// Mouse moved while a button is held.
    Drag(MouseButton),
    /// Mouse moved without buttons held.
    Moved,
    /// Mouse wheel scrolled down.
    ScrollDown,
    /// Mouse wheel scrolled up.
    ScrollUp,
    /// Mouse wheel scrolled left.
    ScrollLeft,
    /// Mouse wheel scrolled right.
    ScrollRight,
}

/// Terminal-agnostic mouse event (0-based column and row).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MouseEvent {
    /// Mouse event kind.
    pub kind: MouseKind,
    /// Zero-based column coordinate.
    pub column: u16,
    /// Zero-based row coordinate.
    pub row: u16,
    /// Modifier keys held during the mouse event.
    pub modifiers: KeyModifiers,
}

/// Terminal-agnostic input event produced by [`Frontend::poll_event`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// Keyboard press/repeat/release event.
    Key(KeyEvent),
    /// Bracketed paste payload.
    Paste(String),
    /// Mouse click, drag, movement, or scroll event.
    Mouse(MouseEvent),
    /// Terminal or window resize in character cells.
    Resize {
        /// New width in columns.
        cols: u16,
        /// New height in rows.
        rows: u16,
    },
    /// Terminal/window gained focus.
    FocusGained,
    /// Terminal/window lost focus.
    FocusLost,
}

/// Abstract display & input backend (implemented by `TerminalFrontend` and future GUI backends).
pub trait Frontend {
    /// Returns the current surface dimensions `(cols, rows)`.
    fn size(&self) -> Result<(u16, u16), UiError>;

    /// Polls for the next [`InputEvent`], waiting up to `timeout`.
    ///
    /// Returns `Ok(None)` when the timeout expires with no event ready.
    fn poll_event(&mut self, timeout: Duration) -> Result<Option<InputEvent>, UiError>;

    /// Diffs and presents `grid` to the output surface.
    fn render(&mut self, grid: &CellGrid) -> Result<(), UiError>;

    /// Marks the entire surface dirty so the next [`Frontend::render`] repaints every cell.
    fn invalidate_all(&mut self);

    /// Asks the terminal or window to put `text` in the system's clipboard. It
    /// doesn't say whether it did.
    fn copy(&mut self, text: &str) -> Result<(), UiError>;

    /// Tears down raw/alternate terminal modes prior to suspending (`SIGTSTP`).
    fn suspend_prepare(&mut self) -> Result<(), UiError>;

    /// Re-arms raw/alternate terminal modes after resuming (`SIGCONT`) and invalidates the grid.
    fn resume_rearm(&mut self) -> Result<(), UiError>;

    /// Writes `text` to the terminal clipboard via OSC 52, if supported by this frontend.
    fn write_osc52(&mut self, _text: &str) -> Result<(), UiError> {
        Err(UiError::Other("OSC 52 clipboard unsupported".to_owned()))
    }
}
