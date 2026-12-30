//! `|` between commands.

/// `text` without the blanks and colons Vim ignores before a command.
pub(crate) fn without_colons(text: &str) -> &str {
    text.trim_start_matches(|c: char| c == ':' || c.is_whitespace())
}

/// The command up to the first `|`, and what follows it. `\|` is a `|` of the
/// command itself.
pub(crate) fn split_bar(text: &str) -> (String, &str) {
    let mut command = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '|' => return (command, &text[at + 1..]),
            '\\' if chars.peek().is_some_and(|&(_, next)| next == '|') => {
                chars.next();
                command.push('|');
            }
            _ => command.push(ch),
        }
    }
    (command, "")
}
