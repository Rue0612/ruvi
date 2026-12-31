//! Links in the documentation of `K`: their text stays and their address
//! goes, since a float has nothing to open it with.

use std::collections::HashSet;
use std::ops::Range;

/// Longest address looked for, in bytes. It bounds the work on a text full
/// of brackets that never close.
const MAX_ADDRESS: usize = 2048;

/// Longest name of an address, in bytes: the limit of `CommonMark`.
const MAX_NAME: usize = 999;

/// The names of the addresses a text lists apart (`[name]: address`).
#[derive(Debug, Default)]
pub(super) struct LinkNames(HashSet<String>);

impl LinkNames {
    /// Keeps the name when `line` gives an address to one.
    pub(super) fn take(&mut self, line: &str) -> bool {
        let name = name_of_address(line);
        self.0.extend(name.map(plain_name));
        name.is_some()
    }

    fn has(&self, name: &str) -> bool {
        name.len() <= MAX_NAME && self.0.contains(&plain_name(name))
    }
}

/// The name in `[name]: address`, if `line` is one.
fn name_of_address(line: &str) -> Option<&str> {
    let (name, address) = line.trim().strip_prefix('[')?.split_once("]:")?;
    let is_name = !name.trim().is_empty() && !name.starts_with('^') && !name.contains(['[', ']']);
    (is_name && !address.trim().is_empty()).then_some(name)
}

/// Names are the same whatever their case and spaces.
fn plain_name(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// `paragraph` with each link as its text alone. Code in it stays as it is.
pub(super) fn without_addresses(paragraph: &str, names: &LinkNames) -> String {
    let mut hidden: Vec<Range<usize>> = Vec::new();
    for text in bracketed(paragraph) {
        let Some(end) = end_of_link(paragraph, &text, names) else {
            continue;
        };
        // An image is a link with `!` before it.
        let image = paragraph[..text.start - 1].ends_with('!');
        hidden.push(text.start - 1 - usize::from(image)..text.start);
        hidden.push(text.end..end);
    }
    hidden.sort_unstable_by_key(|part| part.start);
    let mut out = String::with_capacity(paragraph.len());
    let mut at = 0;
    for part in hidden {
        out.push_str(paragraph.get(at..part.start).unwrap_or_default());
        at = at.max(part.end);
    }
    out.push_str(&paragraph[at..]);
    out
}

/// What is between each `[` and its `]`, outside code.
fn bracketed(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let (mut open, mut found) = (Vec::new(), Vec::new());
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        at += 1;
        match byte {
            b'\\' => at += 1,
            b'`' => at = end_of_code(bytes, at - 1),
            b'[' => open.push(at),
            b']' => found.extend(open.pop().map(|start| start..at - 1)),
            _ => {}
        }
    }
    found
}

/// Where the code that starts with the backticks at `start` ends, or those
/// backticks when nothing closes them.
fn end_of_code(bytes: &[u8], start: usize) -> usize {
    let ticks = |from: usize| bytes[from..].iter().take_while(|b| **b == b'`').count();
    let opening = ticks(start);
    let mut at = start + opening;
    while at < bytes.len() {
        let run = ticks(at);
        if run == opening {
            return at + run;
        }
        at += run.max(1);
    }
    start + opening
}

/// Where the link whose text is at `text` ends, if it is one.
fn end_of_link(all: &str, text: &Range<usize>, names: &LinkNames) -> Option<usize> {
    let shown = &all[text.clone()];
    if shown.trim().is_empty() {
        return None;
    }
    let after = text.end + 1;
    let rest = &all[after..];
    if let Some(address) = rest.strip_prefix('(')
        && let Some(length) = address_length(address)
    {
        return Some(after + 1 + length);
    }
    if let Some((name, _)) = rest.strip_prefix('[').and_then(|r| r.split_once(']'))
        && names.has(if name.is_empty() { shown } else { name })
    {
        return Some(after + name.len() + 2);
    }
    names.has(shown).then_some(after)
}

/// The length of `address "title")`, up to the `)` that closes it.
fn address_length(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut quote = None;
    let mut spaced = false;
    for (at, ch) in text.char_indices().take_while(|(at, _)| *at < MAX_ADDRESS) {
        match (quote, ch) {
            (Some(end), _) if ch == end => quote = None,
            (Some(_), _) => {}
            (None, '<') if at == 0 => quote = Some('>'),
            (None, '"' | '\'') if spaced => quote = Some(ch),
            (None, '(') => depth += 1,
            (None, ')') if depth == 0 => return Some(at + 1),
            (None, ')') => depth -= 1,
            (None, _) if ch.is_whitespace() => spaced = true,
            // Only a title comes after a space.
            (None, _) if spaced => return None,
            (None, _) => {}
        }
    }
    None
}

#[cfg(test)]
#[path = "doc_links_tests.rs"]
mod tests;
