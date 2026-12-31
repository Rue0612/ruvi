//! Emoji that terminals don't agree about.
//!
//! `⚠️`, a flag or a family is one character made of several. Ruvi counts it
//! as two columns, as Unicode says. Many terminals, Alacritty and xterm
//! among them, add up the widths of its parts: one column for `⚠️`, six for
//! a family. What came after it on the line was then drawn beside its place,
//! and the cursor sat on another letter.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::terminal::push_cup;

/// The columns of `text` for a terminal that adds up the widths of its parts,
/// when they are not the `own` ones.
fn columns_of_parts(text: &str, own: usize) -> Option<usize> {
    let mut parts = text.chars();
    if parts.next().is_some() && parts.next().is_none() {
        return None;
    }
    let sum = text.chars().map(|ch| ch.width().unwrap_or(0)).sum();
    (sum != own).then_some(sum)
}

/// Writes `text` at `at`, on a line of `width` columns, when its width is
/// doubtful. Every terminal then shows what comes after it in its place, if
/// the cells before the returned column are written again and the cursor is
/// moved there first. `None` when the width is certain: nothing is written.
pub(super) fn put(
    buf: &mut Vec<u8>,
    (row, col): (u16, u16),
    width: u16,
    text: &str,
) -> Option<u16> {
    let own = text.width();
    let columns = columns_of_parts(text, own)?;
    // A narrower one leaves columns that nothing else clears.
    buf.resize(buf.len() + own, b' ');
    push_cup(buf, row, col);
    let end = col.saturating_add(u16::try_from(columns.max(own)).unwrap_or(u16::MAX));
    if end <= width {
        buf.extend_from_slice(text.as_bytes());
        return Some(end);
    }
    // The whole of it could go on in the next line: its first part stands
    // for it.
    let first = text.chars().next()?;
    buf.extend_from_slice(first.encode_utf8(&mut [0; 4]).as_bytes());
    Some(width)
}

#[cfg(test)]
mod tests {
    use super::super::FrameSerializer;
    use super::*;
    use crate::ui::grid::{CellGrid, CellModifiers, Color};

    const WARNING: &str = "\u{26a0}\u{fe0f}";
    const FAMILY: &str = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";

    fn grid(width: u16, line: &[&str]) -> CellGrid {
        let mut grid = CellGrid::new(width, 1);
        let (fg, bg, none) = (Color::Reset, Color::Reset, CellModifiers::NONE);
        let mut col = 0;
        for text in line {
            grid.set_cell(0, col, text, fg, bg, None, none);
            if text.width() == 2 {
                grid.set_continuation(0, col + 1, fg, bg, None, none);
            }
            col += u16::try_from(text.width()).unwrap();
        }
        grid
    }

    /// What a terminal that adds up the widths of the parts shows.
    #[derive(Default)]
    struct Terminal {
        cells: Vec<char>,
        col: usize,
    }

    impl Terminal {
        fn take(&mut self, bytes: &[u8]) {
            let text = std::str::from_utf8(bytes).unwrap();
            let mut chars = text.chars();
            while let Some(ch) = chars.next() {
                if ch == '\x1b' {
                    let code: String = chars.by_ref().take_while_inclusive_letter().collect();
                    if let Some(place) = code.strip_suffix('H') {
                        let col = place.rsplit(';').next().unwrap();
                        self.col = col.parse::<usize>().unwrap() - 1;
                    }
                    continue;
                }
                let width = ch.width().unwrap_or(0);
                for at in self.col..self.col + width {
                    self.cells[at] = if at == self.col { ch } else { ' ' };
                }
                self.col += width;
            }
        }
    }

    trait UntilLetter: Iterator<Item = char> + Sized {
        fn take_while_inclusive_letter(self) -> std::vec::IntoIter<char> {
            let mut code = Vec::new();
            for ch in self {
                code.push(ch);
                if ch.is_ascii_alphabetic() {
                    break;
                }
            }
            code.into_iter()
        }
    }
    impl<I: Iterator<Item = char>> UntilLetter for I {}

    fn shown(frames: &[CellGrid]) -> String {
        let mut serializer = FrameSerializer::new();
        let mut terminal = Terminal {
            cells: vec!['?'; usize::from(frames[0].width())],
            col: 0,
        };
        for frame in frames {
            terminal.take(serializer.serialize(frame));
        }
        terminal.cells.iter().collect()
    }

    // Why: in Alacritty the text after a warning sign was one column to the
    // left of the cursor.
    #[test]
    fn text_after_a_doubtful_emoji_is_in_its_place() {
        let line = grid(6, &["a", WARNING, "b", "c", "d"]);
        assert_eq!(shown(&[line]), "a\u{26a0} bcd");
        let line = grid(6, &["a", FAMILY, "b", "c", "d"]);
        assert_eq!(shown(&[line]), "a\u{1f468} bcd");
    }

    #[test]
    fn an_emoji_that_arrives_later_spoils_nothing() {
        let before = grid(9, &["a", "x", "y", "b", "c", "d", "e", "f", "g"]);
        let after = grid(9, &["a", FAMILY, "b", "c", "d", "e", "f", "g"]);
        assert_eq!(shown(&[before.clone(), after]), "a\u{1f468} bcdefg");
        let after = grid(9, &["a", WARNING, "b", "c", "d", "e", "f", "g"]);
        assert_eq!(shown(&[before, after]), "a\u{26a0} bcdefg");
    }

    #[test]
    fn a_width_without_doubt_is_left_to_the_serializer() {
        for text in ["a", "\u{4e2d}", "e\u{301}", "\u{1f600}"] {
            assert_eq!(columns_of_parts(text, text.width()), None, "{text}");
        }
    }
}
