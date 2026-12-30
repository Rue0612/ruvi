//! The values next to the code.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use ruvi_core::debug_view::DebugInk;
use ruvi_protocols::dap::types::Variable;

use super::panel::{is_word, short_name};

/// Longest value next to the code.
const INLINE_CHARS: usize = 40;

/// The texts after the end of a row, with how they are drawn.
pub(super) type RowValues = Vec<(DebugInk, String)>;

/// Whether `text` has `word` with no letter next to it.
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + word.len()..]);
        !before.ends_with(is_word) && !after.starts_with(is_word)
    })
}

/// The values to show next to the code of a function: each
/// variable at the first line of the function that names it. `rows` ends at
/// the stop, and `line` gives the text of a row.
pub(super) fn inline_values(
    function: &str,
    locals: &[Variable],
    changed: impl Fn(&Variable) -> bool,
    rows: RangeInclusive<usize>,
    line: impl Fn(usize) -> String,
) -> BTreeMap<usize, RowValues> {
    let mut found: BTreeMap<usize, RowValues> = BTreeMap::new();
    let name = short_name(function).split("::").next().unwrap_or_default();
    let start = format!("fn {name}");
    let Some(first) = rows.clone().rev().find(|&at| has_word(&line(at), &start)) else {
        return found;
    };
    let text: Vec<String> = (first..*rows.end()).map(line).collect();
    for local in locals {
        // What follows `//` only talks about it.
        let names = |text: &String| {
            let code = text.split("//").next().unwrap_or_default();
            has_word(code, &local.name)
        };
        let Some(at) = text.iter().position(names) else {
            continue;
        };
        let mut value: String = local.value.chars().take(INLINE_CHARS).collect();
        if value.len() < local.value.len() {
            value.push('\u{2026}');
        }
        let shown = found.entry(first + at).or_default();
        if !shown.is_empty() {
            shown.push((DebugInk::Faint, ", ".to_owned()));
        }
        let ink = if changed(local) {
            DebugInk::Changed
        } else {
            DebugInk::Faint
        };
        shown.push((ink, format!("{} = {value}", local.name)));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(name: &str, value: &str) -> Variable {
        Variable {
            name: name.to_owned(),
            value: value.to_owned(),
            kind: None,
            variables_reference: 0,
        }
    }

    #[test]
    fn values_are_next_to_the_first_line_that_names_them() {
        let code = [
            "fn address() {}",
            "fn add(a: i32, b: i32) -> i32 { // sum",
            "    let sum = a + b;",
            "    let later = sum;",
            "}",
        ];
        let locals = [
            variable("a", "3"),
            variable("b", "4"),
            variable("sum", &"7".repeat(50)),
            variable("later", "0"),
        ];
        let values = inline_values(
            "demo::add",
            &locals,
            |local| local.name == "b",
            0..=3,
            |row| code[row].to_owned(),
        );
        let long = format!("sum = {}\u{2026}", "7".repeat(INLINE_CHARS));
        let text = |ink, text: &str| (ink, text.to_owned());
        let both = vec![
            text(DebugInk::Faint, "a = 3"),
            text(DebugInk::Faint, ", "),
            text(DebugInk::Changed, "b = 4"),
        ];
        let expected = BTreeMap::from([(1, both), (2, vec![(DebugInk::Faint, long)])]);
        assert_eq!(values, expected);
        let other = inline_values(
            "demo::other",
            &locals,
            |_| false,
            0..=3,
            |row| code[row].to_owned(),
        );
        assert!(other.is_empty());
    }
}
