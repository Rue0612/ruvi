//! How a list marks a file that differs from the last commit.

use super::{Color, UiTheme};
use ruvi_core::git_signs::FileState;

/// The letter of `state`, as in `git status`.
#[must_use]
pub const fn file_state_letter(state: FileState) -> &'static str {
    match state {
        FileState::Modified => "M",
        FileState::Added => "A",
        FileState::Deleted => "D",
        FileState::Untracked => "?",
    }
}

/// The color of that letter.
#[must_use]
pub const fn file_state_fg(state: FileState, theme: &UiTheme) -> Color {
    match state {
        FileState::Modified => theme.git.changed,
        FileState::Added | FileState::Untracked => theme.git.added,
        FileState::Deleted => theme.git.deleted,
    }
}
