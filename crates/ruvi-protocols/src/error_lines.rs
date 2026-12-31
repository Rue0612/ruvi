//! What a program prints to its error output, for the log.

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// The longest piece of a line taken at once. A longer line comes in pieces.
const MAX_PIECE: u64 = 8 * 1024;

/// Gives every line of `errors` to `log` until the program closes it.
///
/// It has to read on whatever comes, because a program whose error output
/// was closed by the reader may stop at its next message.
pub(crate) async fn log_error_lines(
    mut errors: impl AsyncBufRead + Unpin,
    log: impl Fn(std::fmt::Arguments<'_>),
) {
    let mut piece = Vec::new();
    loop {
        piece.clear();
        let mut next = (&mut errors).take(MAX_PIECE);
        let read = next.read_until(b'\n', &mut piece).await;
        if !read.is_ok_and(|len| len > 0) {
            return;
        }
        let text = String::from_utf8_lossy(&piece);
        log(format_args!("{}", text.trim_end().escape_debug()));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    async fn logged(errors: &[u8]) -> Vec<String> {
        let lines = RefCell::new(Vec::new());
        log_error_lines(errors, |line| lines.borrow_mut().push(line.to_string())).await;
        lines.into_inner()
    }

    // Why: the first byte that was no UTF-8 ended the reading, and the
    // program died of its next message.
    #[tokio::test]
    async fn lines_after_a_broken_character_still_come() {
        let lines = logged(b"caf\xe9\nnext\n\nlast").await;
        assert_eq!(lines, ["caf\u{fffd}", "next", "", "last"]);
    }

    #[tokio::test]
    async fn a_line_without_an_end_comes_in_pieces() {
        let max = usize::try_from(MAX_PIECE).unwrap();
        let lines = logged(&vec![b'a'; max * 2 + 3]).await;
        let lengths: Vec<usize> = lines.iter().map(String::len).collect();
        assert_eq!(lengths, [max, max, 3]);
    }

    #[tokio::test]
    async fn control_characters_are_shown_escaped() {
        assert_eq!(logged(b"\x1b[2Jhi\r\n").await, ["\\u{1b}[2Jhi"]);
    }
}
