//! The names in the sections of an `.editorconfig`, such as `[*.{js,ts}]`.
//!
//! The file comes with the project, so no pattern may take long. This one
//! never goes back: it keeps every place of the path that the pattern can have
//! reached so far, and each part of the pattern moves all of them once.

use std::path::{Component, Path};

/// Groups inside groups. A pattern with more matches nothing.
const MAX_DEPTH: usize = 32;
/// The longest number that `{1..9}` compares.
const MAX_DIGITS: usize = 18;

#[derive(Debug, PartialEq)]
enum Part {
    Char(char),
    Slash,
    /// `?`
    One,
    /// `*`
    Star,
    /// `**`
    Stars,
    /// `[a-z]`
    Class {
        not: bool,
        ranges: Vec<(char, char)>,
    },
    /// `{1..9}`
    Number(i64, i64),
    /// `{`, `,` and `}` of a group with more than one name.
    Open,
    Or,
    Close,
}

/// Whether the glob `pattern` names `path`, as in an `.editorconfig`: `*`, `**`,
/// `?`, `[a-z]` and `{one,two}`.
#[must_use]
pub fn glob_matches(pattern: &str, path: &Path) -> bool {
    Target::new(path).matches(pattern)
}

/// A path to match, from the folder of the `.editorconfig`.
pub(crate) struct Target(Vec<char>);

impl Target {
    pub(crate) fn new(path: &Path) -> Self {
        let mut chars = Vec::new();
        for name in path.components() {
            if let Component::Normal(name) = name {
                chars.push('/');
                chars.extend(name.to_string_lossy().chars());
            }
        }
        Self(chars)
    }

    /// Its characters. A match takes as long as these times the pattern's.
    pub(crate) const fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `pattern` names this path. One without a `/` names a file in
    /// any folder.
    pub(crate) fn matches(&self, pattern: &str) -> bool {
        let mut at = Places::new(&self.0, pattern.contains('/'));
        let mut parts = parse(pattern.trim_start_matches('/'));
        if pattern.ends_with('/') {
            parts.push(Part::Star);
        }
        let mut groups: Vec<(Vec<bool>, Vec<bool>)> = Vec::new();
        let mut after_stars = false;
        for part in &parts {
            match part {
                Part::Open if groups.len() == MAX_DEPTH => return false,
                Part::Open => groups.push((at.reached.clone(), vec![false; at.reached.len()])),
                Part::Or => {
                    if let Some((start, ends)) = groups.last_mut() {
                        add(ends, &at.reached);
                        at.reached.clone_from(start);
                    }
                }
                Part::Close => {
                    if let Some((_, ends)) = groups.pop() {
                        add(&mut at.reached, &ends);
                    }
                }
                Part::Char(wanted) => at.step(|c| c == *wanted),
                Part::One => at.step(|c| c != '/'),
                Part::Class { not, ranges } => at.step(|c| {
                    let named = ranges.iter().any(|(from, to)| (from..=to).contains(&&c));
                    c != '/' && named != *not
                }),
                Part::Star => at.spread(|c| c != '/'),
                Part::Stars => at.spread(|_| true),
                Part::Slash => at.slash(after_stars),
                Part::Number(from, to) => at.number(*from, *to),
            }
            after_stars = *part == Part::Stars;
        }
        at.reached.last() == Some(&true)
    }
}

fn add(to: &mut [bool], more: &[bool]) {
    for (to, more) in to.iter_mut().zip(more) {
        *to |= more;
    }
}

/// How many characters of `path` can be behind the pattern.
struct Places<'a> {
    path: &'a [char],
    reached: Vec<bool>,
}

impl<'a> Places<'a> {
    /// At the first name, or at every name.
    fn new(path: &'a [char], first: bool) -> Self {
        let mut reached = vec![false; path.len() + 1];
        for (at, c) in path.iter().enumerate() {
            reached[at + 1] = *c == '/' && (at == 0 || !first);
        }
        Self { path, reached }
    }

    /// Over one character that is `wanted`.
    fn step(&mut self, wanted: impl Fn(char) -> bool) {
        for at in (0..self.path.len()).rev() {
            self.reached[at + 1] = self.reached[at] && wanted(self.path[at]);
        }
        self.reached[0] = false;
    }

    /// Over any number of characters that are `wanted`.
    fn spread(&mut self, wanted: impl Fn(char) -> bool) {
        for at in 0..self.path.len() {
            self.reached[at + 1] |= self.reached[at] && wanted(self.path[at]);
        }
    }

    /// Over a `/`. `**/` can also be no folder at all.
    fn slash(&mut self, after_stars: bool) {
        for at in (0..self.path.len()).rev() {
            let here = after_stars && self.reached[at + 1];
            self.reached[at + 1] = self.path[at] == '/' && (self.reached[at] || here);
        }
        self.reached[0] = false;
    }

    /// Over a whole number in `from..=to`, without zeros in front.
    fn number(&mut self, from: i64, to: i64) {
        let mut next = vec![false; self.reached.len()];
        for start in (0..self.path.len()).filter(|&at| self.reached[at]) {
            let minus = self.path[start] == '-';
            let first = start + usize::from(minus);
            let mut value = 0;
            for (at, c) in self.path.iter().enumerate().skip(first).take(MAX_DIGITS) {
                let Some(digit) = c.to_digit(10) else {
                    break;
                };
                value = value * 10 + i64::from(digit);
                let signed = if minus { -value } else { value };
                next[at + 1] |= (from..=to).contains(&signed);
                if value == 0 {
                    break;
                }
            }
        }
        self.reached = next;
    }
}

fn parse(pattern: &str) -> Vec<Part> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut parts = Vec::new();
    // Each open `{` with its commas, by their places in `parts`.
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        let rest = &chars[at..];
        let part = match c {
            '\\' => match rest.first() {
                Some(&c) if c != '/' => {
                    at += 1;
                    Part::Char(c)
                }
                _ => continue,
            },
            '/' if parts.last() == Some(&Part::Slash) => continue,
            '/' => Part::Slash,
            '?' => Part::One,
            '*' => {
                let more = rest.iter().take_while(|&&c| c == '*').count();
                at += more;
                if more == 0 { Part::Star } else { Part::Stars }
            }
            '[' => match class(rest) {
                Some((part, used)) => {
                    at += used;
                    part
                }
                None => Part::Char(c),
            },
            '{' => {
                if let Some((part, used)) = number_range(rest) {
                    at += used;
                    part
                } else {
                    groups.push((parts.len(), Vec::new()));
                    Part::Char(c)
                }
            }
            ',' => {
                if let Some((_, commas)) = groups.last_mut() {
                    commas.push(parts.len());
                }
                Part::Char(c)
            }
            // `{one}` is no group.
            '}' => match groups.pop() {
                Some((open, commas)) if !commas.is_empty() => {
                    parts[open] = Part::Open;
                    for comma in commas {
                        parts[comma] = Part::Or;
                    }
                    Part::Close
                }
                _ => Part::Char(c),
            },
            _ => Part::Char(c),
        };
        parts.push(part);
    }
    parts
}

/// Reads `a-z]` after a `[`, and says how many characters that took.
fn class(rest: &[char]) -> Option<(Part, usize)> {
    let not = rest.first() == Some(&'!');
    let mut at = usize::from(not);
    let mut ranges: Vec<(char, char)> = Vec::new();
    let next = |at: &mut usize| {
        let c = rest.get(*at).copied().filter(|&c| c != '/')?;
        *at += 1;
        Some(c)
    };
    loop {
        match next(&mut at)? {
            ']' => break,
            '\\' => {
                let c = next(&mut at)?;
                ranges.push((c, c));
            }
            '-' if !ranges.is_empty() && rest.get(at) != Some(&']') => {
                let mut to = next(&mut at)?;
                if to == '\\' {
                    to = next(&mut at)?;
                }
                let from = ranges.last()?.1;
                ranges.push((from, to));
            }
            c => ranges.push((c, c)),
        }
    }
    // `[]` is only text, and `[!]` is any character.
    (not || !ranges.is_empty()).then_some((Part::Class { not, ranges }, at))
}

/// Reads `1..9}` after a `{`, and says how many characters that took.
fn number_range(rest: &[char]) -> Option<(Part, usize)> {
    // Two numbers, `..` and `}`.
    let most = 2 * (MAX_DIGITS + 1) + 3;
    let end = rest.iter().take(most).position(|&c| c == '}')?;
    let text: String = rest[..end].iter().collect();
    let (one, other) = text.split_once("..")?;
    let number = |text: &str| text.parse::<i64>().ok().filter(|_| !text.starts_with('+'));
    let (one, other) = (number(one)?, number(other)?);
    Some((Part::Number(one.min(other), one.max(other)), end + 1))
}

#[cfg(test)]
#[path = "editorconfig_glob_tests.rs"]
mod tests;
