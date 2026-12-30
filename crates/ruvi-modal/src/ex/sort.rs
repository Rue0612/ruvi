//! `:sort`: its options, and the order it gives lines.

use std::cmp::Ordering;

use regex::Regex;

use super::scan_delimited_segment;
use crate::actions::ModalError;

/// What `:sort` compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortBy {
    /// The text itself.
    #[default]
    Text,
    /// The first decimal number (`n`).
    Decimal,
    /// The first hexadecimal number (`x`).
    Hex,
    /// The first octal number (`o`).
    Octal,
    /// The first binary number (`b`).
    Binary,
    /// The first number with a fraction (`f`).
    Float,
}

/// Parsed `:sort[!] [i][n|f|x|o|b][u][r] [/pattern/]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SortSpec {
    /// Last to first (`!`).
    pub reverse: bool,
    /// What is compared.
    pub by: SortBy,
    /// Ignore case (`i`).
    pub ignore_case: bool,
    /// Keep only the first of equal lines (`u`).
    pub unique: bool,
    /// Sort by what matches the pattern, not by what follows it (`r`).
    pub on_match: bool,
    /// Where in the line the compared text is; empty is the last search.
    pub pattern: Option<String>,
}

impl SortSpec {
    /// Parses what follows `:sort`, up to a `|`. Returns the rest.
    pub(super) fn parse(args: &str, reverse: bool) -> Result<(Self, &str), ModalError> {
        let mut spec = Self {
            reverse,
            ..Self::default()
        };
        let mut rest = args;
        while let Some(ch) = rest.chars().next() {
            let after = &rest[ch.len_utf8()..];
            let by = match ch {
                'n' => Some(SortBy::Decimal),
                'x' => Some(SortBy::Hex),
                'o' => Some(SortBy::Octal),
                'b' => Some(SortBy::Binary),
                'f' => Some(SortBy::Float),
                _ => None,
            };
            rest = after;
            match ch {
                '|' => return Ok((spec, after)),
                _ if ch.is_whitespace() => {}
                'i' => spec.ignore_case = true,
                'u' => spec.unique = true,
                'r' => spec.on_match = true,
                _ if by.is_some() && spec.by == SortBy::Text => spec.by = by.unwrap_or_default(),
                _ if ch.is_alphanumeric() || spec.pattern.is_some() => {
                    return Err(ModalError::InvalidCommandArgs(format!(
                        "E474: Invalid argument: {ch}"
                    )));
                }
                delimiter => {
                    let (pattern, after, closed) = scan_delimited_segment(after, delimiter);
                    if !closed {
                        return Err(ModalError::InvalidCommandArgs(
                            "E682: Invalid search pattern or delimiter".to_owned(),
                        ));
                    }
                    spec.pattern = Some(pattern);
                    rest = after;
                }
            }
        }
        Ok((spec, ""))
    }

    /// Sorts `lines` as this command does. `pattern` is the compiled
    /// [`Self::pattern`].
    pub(crate) fn sort(&self, lines: Vec<String>, pattern: Option<&Regex>) -> Vec<String> {
        let mut keyed: Vec<(Key, String)> = lines
            .into_iter()
            .map(|line| (self.key(&line, pattern), line))
            .collect();
        keyed.sort_by(|(a, _), (b, _)| a.compare(b));
        // As in Neovim, `!` turns equal lines around too.
        if self.reverse {
            keyed.reverse();
        }
        if self.unique {
            keyed.dedup_by(|(_, later), (_, kept)| self.same_line(later, kept));
        }
        keyed.into_iter().map(|(_, line)| line).collect()
    }

    fn same_line(&self, a: &str, b: &str) -> bool {
        a == b || (self.ignore_case && a.to_lowercase() == b.to_lowercase())
    }

    fn key(&self, line: &str, pattern: Option<&Regex>) -> Key {
        let text = match pattern.map(|regex| regex.find(line)) {
            None => line,
            Some(None) => "",
            Some(Some(found)) if self.on_match => found.as_str(),
            Some(Some(found)) => &line[found.end()..],
        };
        match self.by {
            SortBy::Text if self.ignore_case => Key::Text(text.to_lowercase()),
            SortBy::Text => Key::Text(text.to_owned()),
            SortBy::Decimal => Key::Whole(whole_number(text, 10, "")),
            SortBy::Hex => Key::Whole(whole_number(text, 16, "0x")),
            SortBy::Octal => Key::Whole(whole_number(text, 8, "")),
            SortBy::Binary => Key::Whole(whole_number(text, 2, "0b")),
            SortBy::Float => Key::Fraction(fraction(text)),
        }
    }
}

enum Key {
    Text(String),
    /// Lines without a number come first.
    Whole(Option<i128>),
    Fraction(f64),
}

impl Key {
    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Whole(a), Self::Whole(b)) => a.cmp(b),
            (Self::Fraction(a), Self::Fraction(b)) => a.total_cmp(b),
            _ => Ordering::Equal,
        }
    }
}

/// The first number of `text` in this base, with the `-` before it. One too
/// long to hold counts as the largest.
fn whole_number(text: &str, radix: u32, prefix: &str) -> Option<i128> {
    let start = text.find(|c: char| c.is_digit(radix))?;
    let negative = text[..start].ends_with('-');
    let digits = &text[start..];
    let digits = digits
        .get(..prefix.len())
        .filter(|head| !prefix.is_empty() && head.eq_ignore_ascii_case(prefix))
        .map(|head| &digits[head.len()..])
        .filter(|after| after.starts_with(|c: char| c.is_digit(radix)))
        .unwrap_or(digits);
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    let number = i128::from_str_radix(&digits[..end], radix).unwrap_or(i128::MAX);
    Some(if negative { -number } else { number })
}

/// The number `text` starts with, after what can't start one; 0 without any.
fn fraction(text: &str) -> f64 {
    let Some(digit) = text.find(|c: char| c.is_ascii_digit()) else {
        return 0.0;
    };
    let before = &text[..digit];
    let before = before.strip_suffix('.').unwrap_or(before);
    let start = before
        .strip_suffix(['-', '+'])
        .map_or(before.len(), str::len);
    let number = &text[start..];
    let mut end = 0;
    // The longest beginning that is a number: `1.5e3` in `1.5e3kg`.
    for (at, ch) in number.char_indices() {
        if !(ch.is_ascii_digit() || matches!(ch, '.' | 'e' | 'E' | '-' | '+')) {
            break;
        }
        if number[..=at].parse::<f64>().is_ok() {
            end = at + 1;
        }
    }
    number[..end].parse().unwrap_or(0.0)
}
