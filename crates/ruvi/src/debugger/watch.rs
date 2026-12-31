//! The variables the user watches. A watched one is a path of names, fields
//! and numbered items that is read from the program's memory: nothing runs.

use super::panel::is_word;
use super::stopped::{LOCAL, VariablePath};

/// First name of the panel's path to what is under a watched variable, so it
/// opens apart from the same one in its group.
pub(super) const WATCH: &str = "Watch";

/// The same, for the window with the value at the cursor.
pub(super) const VALUE: &str = "Value";

/// The path of a variable from the panel's path to it. `None` for a group.
pub(super) fn variable_of(key: &[String]) -> Option<VariablePath> {
    let path = match key {
        [first, rest @ ..] if [WATCH, VALUE].contains(&first.as_str()) => rest,
        _ => key,
    };
    (path.len() > 1).then(|| path.to_vec())
}

/// The path to a variable in the list `list`, [`WATCH`] or [`VALUE`].
pub(super) fn key_in(list: &str, path: &[String]) -> VariablePath {
    let mut key = vec![list.to_owned()];
    key.extend_from_slice(path);
    key
}

/// How Rust writes the variable at `path`: `items[1].price`.
pub(super) fn written(path: &[String]) -> String {
    let mut text = String::new();
    // The first name is the group's.
    for name in path.iter().skip(1) {
        if !text.is_empty() && !name.starts_with('[') {
            text.push('.');
        }
        text.push_str(name);
    }
    text
}

/// The local variable, or the part of one, that `line` names at the byte
/// `at`: up to `price` in `items[1].price` when `at` is on it.
pub(super) fn named_at(line: &str, at: usize) -> Option<VariablePath> {
    let on_word = line.get(at..)?.starts_with(is_word);
    if !on_word {
        return None;
    }
    let end = at
        + line[at..]
            .find(|ch| !is_word(ch))
            .unwrap_or(line.len() - at);
    let mut names = Vec::new();
    let mut rest = &line[..end];
    loop {
        let start = rest.rfind(|ch| !is_word(ch));
        let start = start.map_or(0, |at| {
            at + rest[at..].chars().next().map_or(1, char::len_utf8)
        });
        names.push(rest[start..].to_owned());
        // Not the end of a range, as in `0..end`.
        let before = rest[..start].strip_suffix('.');
        let Some(mut before) = before.filter(|before| !before.ends_with('.')) else {
            break;
        };
        while let Some(open) = before.strip_suffix(']') {
            let (left, number) = open.rsplit_once('[')?;
            number.parse::<usize>().ok()?;
            names.push(format!("[{number}]"));
            before = left;
        }
        rest = before;
    }
    // A number, or what follows a call such as `first().name`.
    let named = |name: &String| name.starts_with('[') || !name.is_empty();
    let starts_with_name = names
        .last()
        .is_some_and(|name| !name.starts_with(|ch: char| ch.is_ascii_digit()));
    if !starts_with_name || !names.iter().all(named) {
        return None;
    }
    names.push(LOCAL.to_owned());
    names.reverse();
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: &str, word: &str) -> Option<String> {
        named_at(line, line.find(word).unwrap()).map(|path| written(&path))
    }

    #[test]
    fn finds_what_the_cursor_is_on() {
        let line = "    sum += items[1].price * self.rate;";
        assert_eq!(at(line, "sum").as_deref(), Some("sum"));
        assert_eq!(at(line, "tems").as_deref(), Some("items"));
        assert_eq!(at(line, "rice").as_deref(), Some("items[1].price"));
        assert_eq!(at(line, "self").as_deref(), Some("self"));
        assert_eq!(at(line, "rate").as_deref(), Some("self.rate"));
        assert_eq!(at("0..end", "end").as_deref(), Some("end"));
        assert_eq!(at("(pair.0).x", "0").as_deref(), Some("pair.0"));
    }

    #[test]
    fn finds_nothing_where_code_would_have_to_run() {
        for (line, word) in [
            ("a + b", "+"),
            ("let n = 12;", "12"),
            ("first().name", "name"),
            ("items[i].price", "price"),
        ] {
            assert_eq!(at(line, word), None, "{line}");
        }
        assert_eq!(named_at("a", 1), None);
    }

    #[test]
    fn a_watched_variable_opens_apart() {
        let path = named_at("point.x", 6).unwrap();
        let key = key_in(WATCH, &path);
        assert_ne!(key, path);
        assert_eq!(variable_of(&key), Some(path.clone()));
        assert_eq!(variable_of(&path), Some(path));
        assert_eq!(variable_of(&[LOCAL.to_owned()]), None);
    }
}
