//! How a changed line looks (`[git_signs]` in `config.toml`).

use unicode_width::UnicodeWidthChar;

use super::GitSign;

/// The character of each sign in the sign column; `None` draws none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitSignChars {
    /// A new line.
    pub add: Option<char>,
    /// A changed line.
    pub change: Option<char>,
    /// Lines deleted below.
    pub delete: Option<char>,
    /// Lines deleted above the first line.
    pub top_delete: Option<char>,
    /// A changed line, with more lines deleted than added.
    pub change_delete: Option<char>,
    /// A line of an untracked file.
    pub untracked: Option<char>,
}

/// The characters of gitsigns.nvim as Rue's configuration has them.
impl Default for GitSignChars {
    fn default() -> Self {
        Self {
            add: Some('+'),
            change: Some('~'),
            delete: Some('_'),
            top_delete: Some('\u{203e}'),
            change_delete: Some('~'),
            untracked: Some('\u{2506}'),
        }
    }
}

impl GitSignChars {
    /// The character of `sign`.
    #[must_use]
    pub const fn of(&self, sign: GitSign) -> Option<char> {
        match sign {
            GitSign::Add => self.add,
            GitSign::Change => self.change,
            GitSign::Delete => self.delete,
            GitSign::TopDelete => self.top_delete,
            GitSign::ChangeDelete => self.change_delete,
            GitSign::Untracked => self.untracked,
        }
    }

    /// The sign character a user wrote: none for an empty text, `default`
    /// for one that isn't a single cell wide.
    #[must_use]
    pub fn parse(text: &str, default: Option<char>) -> Option<char> {
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (None, _) => None,
            (Some(c), None) if c.width() == Some(1) => Some(c),
            _ => default,
        }
    }
}

/// Which parts of a changed line show its change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitSignStyle {
    /// A character in the sign column.
    pub signs: bool,
    /// The color of the line number.
    pub number: bool,
    /// The background of the line.
    pub line: bool,
    /// The background of the line's number and signs.
    pub backline: bool,
    /// The characters of the signs.
    pub chars: GitSignChars,
}

impl Default for GitSignStyle {
    fn default() -> Self {
        Self {
            signs: true,
            number: true,
            line: false,
            backline: false,
            chars: GitSignChars::default(),
        }
    }
}

impl GitSignStyle {
    /// What a line with `sign` shows.
    #[must_use]
    pub const fn cell(&self, sign: GitSign) -> GitCell {
        GitCell {
            sign,
            glyph: if self.signs {
                self.chars.of(sign)
            } else {
                None
            },
            number: self.number,
            line: self.line,
            backline: self.backline,
        }
    }
}

/// What one changed line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitCell {
    /// The kind of change, which gives the colors.
    pub sign: GitSign,
    /// The character in the sign column.
    pub glyph: Option<char>,
    /// Color the line number.
    pub number: bool,
    /// Color the line's background.
    pub line: bool,
    /// Color the background of the number and the signs.
    pub backline: bool,
}
