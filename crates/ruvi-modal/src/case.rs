//! `gu`, `gU`, `g~` and `g?`: what each one does to a piece of text.

/// How a case operator changes text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaseChange {
    /// Lower case (`gu`).
    Lower,
    /// Upper case (`gU`).
    Upper,
    /// Swap the case (`g~`).
    Toggle,
    /// Move each ASCII letter 13 places (`g?`).
    Rot13,
}

impl CaseChange {
    pub(crate) fn apply(self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            match self {
                Self::Lower => out.extend(ch.to_lowercase()),
                Self::Upper => out.extend(ch.to_uppercase()),
                Self::Toggle if ch.is_lowercase() => out.extend(ch.to_uppercase()),
                Self::Toggle if ch.is_uppercase() => out.extend(ch.to_lowercase()),
                Self::Rot13 => out.push(rot13(ch)),
                Self::Toggle => out.push(ch),
            }
        }
        out
    }
}

const fn rot13(ch: char) -> char {
    match ch {
        'a'..='m' | 'A'..='M' => (ch as u8 + 13) as char,
        'n'..='z' | 'N'..='Z' => (ch as u8 - 13) as char,
        _ => ch,
    }
}
