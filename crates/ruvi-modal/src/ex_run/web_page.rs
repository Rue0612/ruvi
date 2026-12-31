//! `gx`: the web page whose address is in the text. The host asks before it
//! opens one, since the text may come from anyone (decision 0143).

use super::*;

/// Custom command id `gx` produces, with the address (`"page.open <address>"`).
pub const OPEN_PAGE_COMMAND: &str = "page.open";

const SCHEMES: [&str; 2] = ["https://", "http://"];
/// Characters besides blanks that no address has, so one ends there.
const AROUND_AN_ADDRESS: [char; 8] = ['"', '\'', '`', '<', '>', '\\', '{', '}'];
/// Characters that end a sentence, not an address.
const AFTER_AN_ADDRESS: [char; 6] = ['.', ',', ':', ';', '!', '?'];
const BRACKETS: [(char, char); 2] = [('(', ')'), ('[', ']')];

impl ModalEngine {
    /// `gx`: asks the host to open the address at the cursor, or the next one
    /// on the line.
    pub(crate) fn open_page(editor: &EditorState) -> Result<DispatchOutcome, ModalError> {
        let (row, col) = editor.cursor_row_byte_col();
        let line = editor.active_buffer().line(row).map(|l| l.to_string());
        let address = line
            .as_deref()
            .and_then(|line| address_at(line, col))
            .ok_or_else(|| ModalError::NoSuchFile("No web address under the cursor".to_owned()))?;
        let id = CommandId::new(format!("{OPEN_PAGE_COMMAND} {address}"));
        Ok(DispatchOutcome::Custom(id))
    }
}

/// The first address of `line` that ends after byte `col`.
fn address_at(line: &str, col: usize) -> Option<&str> {
    let mut from = 0;
    while let Some(start) = next_scheme(&line[from..]).map(|at| from + at) {
        let address = whole_address(&line[start..]);
        from = start + address.len();
        if col < from {
            return Some(address);
        }
    }
    None
}

fn next_scheme(text: &str) -> Option<usize> {
    SCHEMES.iter().filter_map(|scheme| text.find(scheme)).min()
}

/// The address that `text` starts with, without the marks around it.
fn whole_address(text: &str) -> &str {
    let ends = |ch: char| ch.is_whitespace() || ch.is_control() || AROUND_AN_ADDRESS.contains(&ch);
    // A link's text may hold an address too: `[https://a](https://a)`.
    let end = text.find(ends).unwrap_or(text.len());
    let mut address = &text[..text[..end].find("](").unwrap_or(end)];
    loop {
        let unpaired = BRACKETS.iter().any(|&(open, close)| {
            address.ends_with(close)
                && address.matches(close).count() > address.matches(open).count()
        });
        match address.strip_suffix(|ch| unpaired || AFTER_AN_ADDRESS.contains(&ch)) {
            Some(shorter) => address = shorter,
            None => return address,
        }
    }
}
