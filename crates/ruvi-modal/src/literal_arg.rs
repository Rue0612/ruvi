//! The character that a key gives to the command waiting for one.

use crate::grammar::LiteralArg;
use crate::scopes::{KeyCode, KeyPress};

impl LiteralArg {
    /// What `key` types after a command such as `f` or `r`.
    pub(crate) fn char_of(self, key: KeyPress) -> Option<char> {
        if key.modifiers.ctrl || key.modifiers.alt {
            return None;
        }
        match key.code {
            KeyCode::Char(ch) => Some(ch),
            KeyCode::Tab if matches!(self, Self::FindChar(_) | Self::ReplaceChar) => Some('\t'),
            KeyCode::Enter if self == Self::ReplaceChar => Some('\n'),
            _ => None,
        }
    }
}
