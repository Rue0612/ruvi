//! Text shown on a closed fold's line (Rue's `foldtext`).
//!
//! A closed fold shows its first line, indentation kept, followed by a short
//! summary of what is hidden: `fn login(user: &str) {...}`. The summary comes
//! from the fold's first and last lines only (see [`fold_summary`]); when the
//! first line ends with the opener that the summary repeats, that opener is
//! dropped from the line so the whole `{...}` can be drawn in one color.

/// The two parts of a closed fold's line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldText {
    /// The fold's first line: tabs as single spaces, trailing space trimmed,
    /// and a trailing opener dropped when the summary repeats it. Each byte
    /// is at the same offset as in the buffer line, so syntax highlight
    /// spans of the line apply to it unchanged.
    pub head: String,
    /// Summary of the hidden lines, such as `{...}` or `(...);`.
    pub summary: String,
}

impl FoldText {
    /// Builds the fold line text from the fold's first and last buffer lines
    /// (line endings allowed).
    #[must_use]
    pub fn new(first_line: &str, last_line: &str) -> Self {
        let first_line = first_line.trim_end_matches(['\n', '\r']);
        let head = first_line.replace('\t', " ");
        let head = head.trim_end();
        let (summary, drop) = fold_summary(head, last_line);
        let head = if drop {
            // The opener is one ASCII byte: `{`, `(` or `[`.
            &head[..head.len() - 1]
        } else {
            head
        };
        Self {
            head: head.to_owned(),
            summary,
        }
    }
}

const fn matching_closer(opener: char) -> Option<char> {
    match opener {
        '{' => Some('}'),
        '(' => Some(')'),
        '[' => Some(']'),
        _ => None,
    }
}

const fn matching_opener(closer: char) -> Option<char> {
    match closer {
        '}' => Some('{'),
        ')' => Some('('),
        ']' => Some('['),
        _ => None,
    }
}

/// Summarizes a fold from its first and last lines. Returns the summary and
/// whether the opener at the end of `first` moves into it (and should be
/// dropped from the shown line).
///
/// - `fn login(user: &str) {` + `}` gives `{...}`, dropping `{`.
/// - `fn login(` + `}` gives `(...){...}`, dropping `(`.
/// - `fn login() -> bool` + `}` gives ` {...}`.
/// - `let token = login(` + `);` gives `(...);`.
/// - `local function add(a, b)` + `end` gives `...`.
#[must_use]
pub fn fold_summary(first: &str, last: &str) -> (String, bool) {
    let first = first.trim_end();
    let last = last.trim();
    let closing_len = last
        .find(|c: char| !matches!(c, ']' | '}' | ')'))
        .unwrap_or(last.len());
    let (closing, rest) = last.split_at(closing_len);
    let extra_len = rest
        .find(|c: char| !matches!(c, ',' | ';'))
        .unwrap_or(rest.len());
    let extra = &rest[..extra_len];
    let opener = first
        .chars()
        .next_back()
        .filter(|c| matching_closer(*c).is_some());
    let closer = opener.and_then(matching_closer);
    let first_closing = closing.chars().next();

    // The last line closes the first one: `use crate::{` + `};`.
    if let Some(open) = opener
        && first_closing.is_some()
        && first_closing == closer
    {
        return (format!("{open}...{closing}{extra}"), true);
    }

    // Signature and body brace on different lines: `fn login()` + `}`.
    if opener.is_none() && first_closing == Some('}') && !first.ends_with('}') {
        return (format!(" {{...}}{extra}"), false);
    }

    // Body brace inside the fold: `fn login(` reads `fn login(...){...}`.
    let mut out = String::new();
    if let Some(open) = opener {
        out.push(open);
    }
    out.push_str("...");
    if let Some(close) = closer {
        out.push(close);
    }
    if let Some(close) = first_closing
        && let Some(last_open) = matching_opener(close)
        && Some(last_open) != opener
    {
        out.push(last_open);
        out.push_str("...");
        out.push(close);
    }
    out.push_str(extra);
    (out, opener.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 9 cases of Rue's `tests/fold_summary_check.lua`.
    const CASES: [(&str, &str, &str, &str, bool); 9] = [
        (
            "rust function",
            "fn login(user: &str) {",
            "}",
            "{...}",
            true,
        ),
        (
            "rust multi-line signature",
            "fn login(",
            "}",
            "(...){...}",
            true,
        ),
        (
            "body brace on the last line",
            "fn login() -> bool",
            "}",
            " {...}",
            false,
        ),
        (
            "rust struct literal with semicolon",
            "let config = Config {",
            "  };",
            "{...};",
            true,
        ),
        (
            "call with arguments on several lines",
            "let token = login(",
            ");",
            "(...);",
            true,
        ),
        (
            "lua function",
            "local function add(a, b)",
            "end",
            "...",
            false,
        ),
        ("json object", "{", "}", "{...}", true),
        (
            "trailing whitespace on the first line",
            "local config = {   ",
            "}",
            "{...}",
            true,
        ),
        (
            "comment after the closing brace",
            "local config = {",
            "} -- end",
            "{...}",
            true,
        ),
    ];

    #[test]
    fn fold_summary_matches_rues_nine_cases() {
        for (name, first, last, summary, drop) in CASES {
            assert_eq!(
                fold_summary(first, last),
                (summary.to_owned(), drop),
                "{name}"
            );
        }
    }

    #[test]
    fn fold_text_keeps_indent_and_drops_the_repeated_opener() {
        let rendered = |first: &str, last: &str| {
            let t = FoldText::new(first, last);
            format!("{}{}", t.head, t.summary)
        };
        // The "Rendered" column of Rue's spec.
        assert_eq!(
            rendered("fn login(user: &str) {\n", "}\n"),
            "fn login(user: &str) {...}"
        );
        assert_eq!(rendered("fn login(", "}"), "fn login(...){...}");
        assert_eq!(
            rendered("fn login() -> bool", "}"),
            "fn login() -> bool {...}"
        );
        assert_eq!(
            rendered("let config = Config {", "  };"),
            "let config = Config {...};"
        );
        assert_eq!(
            rendered("let token = login(", ");"),
            "let token = login(...);"
        );
        assert_eq!(
            rendered("local function add(a, b)", "end"),
            "local function add(a, b)..."
        );
        assert_eq!(rendered("{", "}"), "{...}");
        assert_eq!(rendered("local config = {   ", "}"), "local config = {...}");
        assert_eq!(
            rendered("local config = {", "} -- end"),
            "local config = {...}"
        );

        let t = FoldText::new("\t    if x {\r\n", "    }");
        assert_eq!(t.head, "     if x ");
        assert_eq!(t.summary, "{...}");
        // Same byte offsets as the buffer line: `\t` became one space.
        assert_eq!(t.head.find("if"), "\t    if x {".find("if"));
    }

    #[test]
    fn odd_lines_do_not_panic() {
        assert_eq!(fold_summary("", ""), ("...".to_owned(), false));
        assert_eq!(
            fold_summary("a [", "])};,x"),
            ("[...])};,".to_owned(), true)
        );
        assert_eq!(fold_summary("é(", ")"), ("(...)".to_owned(), true));
        assert_eq!(FoldText::new("   ", "").head, "");
    }
}
