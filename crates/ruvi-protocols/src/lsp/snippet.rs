//! LSP snippets: the text they become and the fields the cursor goes through.
//!
//! A snippet comes from a language server, so its size and nesting are not
//! trusted: reading one takes time in line with its length, and
//! `MAX_DEPTH`, `MAX_STOPS` and `MAX_REPEATED_BYTES` keep the result small.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// Placeholders inside placeholders that are read; deeper ones stay as text.
const MAX_DEPTH: usize = 32;

/// Stops that are read; the text of later ones is just text.
const MAX_STOPS: usize = 1000;

/// Text that the fields that repeat another one may add in all.
const MAX_REPEATED_BYTES: usize = 64 * 1024;

/// The number of the field where the cursor ends.
pub const LAST_STOP: u32 = 0;

/// A place of the text that belongs to a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetStop {
    /// The field's number: `1`, `2`… in the order they are filled, then
    /// [`LAST_STOP`].
    pub number: u32,
    /// Its bytes in the text.
    pub range: Range<usize>,
    /// The stop whose text holds this one, as an index into the stops.
    pub parent: Option<usize>,
    /// Whether the cursor goes here. The other stops of the same number
    /// repeat its text.
    pub main: bool,
}

/// A snippet as plain text and its stops, in the order of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// The text to insert.
    pub text: String,
    /// Always at least one: the end of the text when there is no `$0`.
    pub stops: Vec<SnippetStop>,
}

impl Snippet {
    /// Reads `source`. Placeholders keep their default text (`${1:name}` →
    /// `name`), choices their first option, variables their default or
    /// nothing, and a field that repeats another starts with the same text.
    /// What isn't valid stays as text.
    #[must_use]
    pub fn parse(source: &str) -> Self {
        let chars: Vec<char> = source.chars().collect();
        let closing = closing_braces(&chars);
        let read = |texts: HashMap<u32, String>| {
            let mut parser = Parser {
                chars: &chars,
                closing: &closing,
                texts,
                repeated: 0,
                text: String::with_capacity(source.len()),
                stops: Vec::new(),
            };
            parser.read(0..chars.len(), None, 0);
            (parser.text, parser.stops)
        };
        let (mut text, mut stops) = read(HashMap::new());
        let mains = main_stops(&stops);
        let repeats = stops.len() > mains.len();
        if repeats {
            let texts = mains
                .iter()
                .map(|(&number, &at)| (number, text[stops[at].range.clone()].to_owned()))
                .collect();
            (text, stops) = read(texts);
        }
        for &at in mains.values() {
            stops[at].main = true;
        }
        if !mains.contains_key(&LAST_STOP) {
            stops.push(SnippetStop {
                number: LAST_STOP,
                range: text.len()..text.len(),
                parent: None,
                main: true,
            });
        }
        Self { text, stops }
    }
}

/// For each number, the stop the cursor goes to: the first with a text of its
/// own, or the first.
fn main_stops(stops: &[SnippetStop]) -> BTreeMap<u32, usize> {
    let mut mains = BTreeMap::new();
    for (at, stop) in stops.iter().enumerate() {
        let main = mains.entry(stop.number).or_insert(at);
        if stops[*main].range.is_empty() && !stop.range.is_empty() {
            *main = at;
        }
    }
    mains
}

/// Where the `{` of each `${` closes, by its place in `chars`.
fn closing_braces(chars: &[char]) -> HashMap<usize, usize> {
    let mut closing = HashMap::new();
    let mut open = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 1,
            '$' if chars.get(at + 1) == Some(&'{') => {
                open.push(at + 1);
                at += 1;
            }
            '}' => {
                if let Some(start) = open.pop() {
                    closing.insert(start, at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    closing
}

struct Parser<'a> {
    chars: &'a [char],
    closing: &'a HashMap<usize, usize>,
    /// The text of each field, for the stops that have none of their own.
    texts: HashMap<u32, String>,
    repeated: usize,
    text: String,
    stops: Vec<SnippetStop>,
}

impl Parser<'_> {
    fn read(&mut self, range: Range<usize>, parent: Option<usize>, depth: usize) {
        let mut at = range.start;
        while at < range.end {
            let ch = self.chars[at];
            let next = self.chars.get(at + 1).filter(|_| at + 1 < range.end);
            match (ch, next) {
                ('\\', Some(&escaped @ ('$' | '}' | '\\'))) => {
                    self.text.push(escaped);
                    at += 2;
                }
                ('$', Some(next)) if next.is_ascii_digit() => {
                    let end = self.end_of(at + 1..range.end, char::is_ascii_digit);
                    self.stop(at + 1..end, None, parent, depth);
                    at = end;
                }
                ('$', Some(next)) if is_name_start(*next) => {
                    at = self.end_of(at + 1..range.end, is_name);
                }
                ('$', Some('{')) => match self.closing.get(&(at + 1)) {
                    Some(&end) if depth < MAX_DEPTH && end < range.end => {
                        self.braces(at + 2..end, parent, depth);
                        at = end + 1;
                    }
                    _ => {
                        self.text.push(ch);
                        at += 1;
                    }
                },
                _ => {
                    self.text.push(ch);
                    at += 1;
                }
            }
        }
    }

    /// What is between `${` and `}`.
    fn braces(&mut self, range: Range<usize>, parent: Option<usize>, depth: usize) {
        let name_end = self.end_of(range.clone(), is_name);
        let name = range.start..name_end;
        let rest = (name_end < range.end).then(|| (self.chars[name_end], name_end + 1..range.end));
        let is_stop = !name.is_empty() && self.chars[name.clone()].iter().all(char::is_ascii_digit);
        if is_stop {
            self.stop(name, rest, parent, depth);
        } else if let Some((':', default)) = rest {
            self.read(default, parent, depth + 1);
        }
    }

    /// Adds the stop numbered by the digits at `name`.
    fn stop(
        &mut self,
        name: Range<usize>,
        rest: Option<(char, Range<usize>)>,
        parent: Option<usize>,
        depth: usize,
    ) {
        let digits: String = self.chars[name].iter().collect();
        let Ok(number) = digits.parse() else {
            return;
        };
        let at = self.stops.len();
        if at == MAX_STOPS {
            if let Some((':', default)) = rest {
                self.read(default, parent, depth + 1);
            }
            return;
        }
        let start = self.text.len();
        self.stops.push(SnippetStop {
            number,
            range: start..start,
            parent,
            main: false,
        });
        match rest {
            Some((':', default)) => self.read(default, Some(at), depth + 1),
            Some(('|', choices)) => self.first_choice(choices),
            // `/` starts a change to the repeated text, which Ruvi doesn't do.
            _ => {}
        }
        if self.text.len() == start
            && let Some(text) = self.texts.get(&number)
            && self.repeated + text.len() <= MAX_REPEATED_BYTES
        {
            self.repeated += text.len();
            self.text.push_str(text);
        }
        self.stops[at].range.end = self.text.len();
    }

    fn first_choice(&mut self, range: Range<usize>) {
        let mut choices = self.chars[range].iter();
        while let Some(&ch) = choices.next() {
            match ch {
                ',' | '|' => return,
                '\\' => self.text.extend(choices.next()),
                _ => self.text.push(ch),
            }
        }
    }

    fn end_of(&self, range: Range<usize>, belongs: fn(&char) -> bool) -> usize {
        let len = self.chars[range.clone()]
            .iter()
            .take_while(|ch| belongs(ch))
            .count();
        range.start + len
    }
}

fn is_name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature that `end_of` takes, as `char::is_ascii_digit`"
)]
const fn is_name(ch: &char) -> bool {
    ch.is_ascii_alphanumeric() || *ch == '_'
}

#[cfg(test)]
#[path = "snippet_tests.rs"]
mod tests;
