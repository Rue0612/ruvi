//! The short text of one screen cell, kept inside the cell.

/// Up to [`InlineText::CAPACITY`] bytes of UTF-8, stored without allocating.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineText {
    len: u8,
    /// The text, then zeros, so that equal texts have equal bytes.
    bytes: [u8; Self::CAPACITY],
}

impl InlineText {
    /// The longest text it holds, in bytes. With it a `CellGrapheme` is 24
    /// bytes.
    pub const CAPACITY: usize = 22;

    /// A single space, the text of a blank cell.
    pub const SPACE: Self = {
        let mut bytes = [0; Self::CAPACITY];
        bytes[0] = b' ';
        Self { len: 1, bytes }
    };

    /// Stores `text`, or returns `None` when it is longer than
    /// [`Self::CAPACITY`].
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let mut bytes = [0; Self::CAPACITY];
        bytes
            .get_mut(..text.len())?
            .copy_from_slice(text.as_bytes());
        let len = u8::try_from(text.len()).ok()?;
        Some(Self { len, bytes })
    }

    /// The stored text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // `new` copied a whole `&str`, so the check never fails.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_any_text_up_to_the_capacity() {
        let full = "x".repeat(InlineText::CAPACITY);
        for text in [
            "",
            " ",
            "é",
            "界",
            "🦀",
            "🇧🇷",
            "👩🏽\u{200D}💻",
            full.as_str(),
        ] {
            assert_eq!(InlineText::new(text).unwrap().as_str(), text);
        }
    }

    #[test]
    fn refuses_longer_text_instead_of_cutting_it() {
        let long = "x".repeat(InlineText::CAPACITY + 1);
        assert_eq!(InlineText::new(&long), None);
        // A wide character that would cross the end.
        let split = format!("{}界", "x".repeat(InlineText::CAPACITY - 1));
        assert_eq!(InlineText::new(&split), None);
    }

    #[test]
    fn texts_are_equal_only_when_every_byte_is() {
        assert_eq!(InlineText::new(" "), Some(InlineText::SPACE));
        assert_ne!(InlineText::new("a"), InlineText::new("a\0"));
        assert_ne!(InlineText::new("a"), InlineText::new("b"));
    }

    #[test]
    fn a_cell_stays_as_small_as_with_a_library() {
        assert_eq!(size_of::<crate::ui::grid::CellGrapheme>(), 24);
        assert_eq!(size_of::<crate::ui::grid::Cell>(), 40);
    }
}
