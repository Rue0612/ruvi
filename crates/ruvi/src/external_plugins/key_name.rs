//! A key as a person reads it, in the hints of plugins' windows and of the
//! home: `Enter` and `Ctrl-o`, where a plugin writes `<CR>` and `<C-o>`.

use std::borrow::Cow;

/// Keys whose notation is not the word people use.
const KEY_NAMES: [(&str, &str); 3] = [("CR", "Enter"), ("BS", "Backspace"), ("lt", "<")];

/// The letters of the keys held with another one.
const HELD: [(&str, &str); 4] = [
    ("C-", "Ctrl-"),
    ("S-", "Shift-"),
    ("A-", "Alt-"),
    ("M-", "Alt-"),
];

/// The key written as `notation`, as a person reads it. What is not one key
/// between `<` and `>` stays as it is.
pub(super) fn key_name(notation: &str) -> Cow<'_, str> {
    let inside = notation
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .filter(|key| !key.is_empty() && !key.contains(['<', '>']));
    let Some(mut key) = inside else {
        return Cow::Borrowed(notation);
    };
    let mut held = String::new();
    while let Some((rest, name)) = HELD.iter().find_map(|(short, name)| {
        let (start, rest) = key.split_at_checked(short.len())?;
        (start.eq_ignore_ascii_case(short) && !rest.is_empty()).then_some((rest, name))
    }) {
        held.push_str(name);
        key = rest;
    }
    let named = |(short, _): &&(&str, &str)| short.eq_ignore_ascii_case(key);
    let key = KEY_NAMES.iter().find(named).map_or(key, |&(_, name)| name);
    if held.is_empty() {
        return Cow::Borrowed(key);
    }
    Cow::Owned(held + key)
}

#[cfg(test)]
mod tests {
    use super::key_name;

    #[test]
    fn a_key_reads_as_people_say_it() {
        for (notation, name) in [
            ("<CR>", "Enter"),
            ("<cr>", "Enter"),
            ("<BS>", "Backspace"),
            ("<Esc>", "Esc"),
            ("<Space>", "Space"),
            ("<C-o>", "Ctrl-o"),
            ("<S-Tab>", "Shift-Tab"),
            ("<C-S-CR>", "Ctrl-Shift-Enter"),
            ("<M-x>", "Alt-x"),
            ("<C-->", "Ctrl--"),
            ("<lt>", "<"),
        ] {
            assert_eq!(key_name(notation), name, "{notation}");
        }
    }

    #[test]
    fn what_is_not_one_named_key_stays() {
        for text in ["q", "<", "<>", "gd", "<C-x><C-y>", "é", "<é>x", ""] {
            assert_eq!(key_name(text), text);
        }
    }
}
