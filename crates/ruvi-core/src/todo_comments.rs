//! Todo comment highlights, like folke/todo-comments.nvim.
//!
//! A port of the plugin's highlighter with Rue's options (`signs = false`,
//! everything else default): keywords such as `TODO:` or `FIXME:` inside a
//! comment get a colored badge, the text after them takes the keyword color,
//! and the following comment lines continue that color (multiline todos).
//! Behavior is checked against the plugin in `tests/todo_comments_oracle.rs`.

/// Lines longer than this many bytes are never highlighted (`max_line_len`).
pub const MAX_LINE_LEN: usize = 400;

/// The keyword groups of todo-comments.nvim; each one has its own color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TodoKind {
    /// `FIX`, `FIXME`, `BUG`, `FIXIT`, `ISSUE`.
    Fix,
    /// `TODO`.
    Todo,
    /// `HACK`.
    Hack,
    /// `WARN`, `WARNING`, `XXX`.
    Warn,
    /// `PERF`, `OPTIM`, `PERFORMANCE`, `OPTIMIZE`.
    Perf,
    /// `NOTE`, `INFO`.
    Note,
    /// `TEST`, `TESTING`, `PASSED`, `FAILED`.
    Test,
}

/// Every keyword, longest first, as the plugin builds its regex alternation.
const KEYWORDS: &[(&str, TodoKind)] = &[
    ("PERFORMANCE", TodoKind::Perf),
    ("OPTIMIZE", TodoKind::Perf),
    ("TESTING", TodoKind::Test),
    ("WARNING", TodoKind::Warn),
    ("PASSED", TodoKind::Test),
    ("FAILED", TodoKind::Test),
    ("FIXME", TodoKind::Fix),
    ("FIXIT", TodoKind::Fix),
    ("ISSUE", TodoKind::Fix),
    ("OPTIM", TodoKind::Perf),
    ("TODO", TodoKind::Todo),
    ("HACK", TodoKind::Hack),
    ("WARN", TodoKind::Warn),
    ("PERF", TodoKind::Perf),
    ("NOTE", TodoKind::Note),
    ("INFO", TodoKind::Note),
    ("TEST", TodoKind::Test),
    ("FIX", TodoKind::Fix),
    ("BUG", TodoKind::Fix),
    ("XXX", TodoKind::Warn),
];

/// Highlights of one buffer row, as byte ranges `[start, end)` of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TodoRow {
    /// Keyword group, which picks the colors.
    pub kind: TodoKind,
    /// The keyword badge (`TodoBg`): one cell on each side of the keyword.
    /// `None` on continuation lines of a multiline todo.
    pub badge: Option<(usize, usize)>,
    /// The todo text (`TodoFg`): from the keyword end (or, on continuation
    /// lines, the keyword column) to the end of the line.
    pub text: (usize, usize),
}

/// A vim `iskeyword` character (`@,48-57,_,192-255`).
fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || !c.is_ascii()
}

/// Matches `line` like the plugin's vim regex `\v\C.*<(KEYWORDS)\s*:`.
///
/// The greedy `.*` makes the last keyword followed by a colon win, but the
/// returned start is the first plain occurrence of that keyword in the line,
/// exactly like the plugin's `str:find(match, 1, true)`. Returns the keyword
/// byte range and its group.
#[must_use]
pub fn match_line(line: &str) -> Option<(usize, usize, TodoKind)> {
    if line.len() > MAX_LINE_LEN {
        return None;
    }
    let bytes = line.as_bytes();
    let (keyword, kind) = (0..line.len()).rev().find_map(|p| {
        if !line.is_char_boundary(p) || line[..p].chars().next_back().is_some_and(is_word_char) {
            return None;
        }
        let rest = &line[p..];
        KEYWORDS.iter().copied().find(|&(kw, _)| {
            rest.starts_with(kw) && {
                let after = &bytes[p + kw.len()..];
                let ws = after
                    .iter()
                    .take_while(|&&b| b == b' ' || b == b'\t')
                    .count();
                after.get(ws) == Some(&b':')
            }
        })
    })?;
    let start = line.find(keyword)?;
    Some((start, start + keyword.len(), kind))
}

/// Computes todo highlights for consecutive `lines`, like the plugin's
/// `highlight(buf, first, last)`.
///
/// `is_comment(i, col)` says whether byte `col` of `lines[i]` is inside a
/// tree-sitter `comment` capture. A keyword only counts in a comment; lines
/// after it continue the todo while the byte after the keyword column is
/// still in a comment and the line reaches the keyword column.
pub fn compute(
    lines: &[&str],
    mut is_comment: impl FnMut(usize, usize) -> bool,
) -> Vec<Option<TodoRow>> {
    let mut last: Option<(TodoKind, usize)> = None;
    let mut out = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let mut row = None;
        if let Some((start, end, kind)) = match_line(line)
            && is_comment(i, start)
        {
            last = Some((kind, start));
            row = Some(TodoRow {
                kind,
                badge: Some((start.saturating_sub(1), (end + 1).min(line.len()))),
                text: (end, line.len()),
            });
        }
        if row.is_none()
            && let Some((kind, start)) = last
        {
            if line.len() > start && is_comment(i, start + 1) {
                row = Some(TodoRow {
                    kind,
                    badge: None,
                    text: (start, line.len()),
                });
            } else {
                last = None;
            }
        }
        out.push(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_last_keyword_with_colon() {
        assert_eq!(
            match_line("-- NOTE: see TODO: later"),
            Some((13, 17, TodoKind::Todo))
        );
        assert_eq!(match_line("-- FIXME: x"), Some((3, 8, TodoKind::Fix)));
        assert_eq!(match_line("-- XTODO: no"), None);
        assert_eq!(match_line("-- todo: no"), None);
        assert_eq!(match_line("-- TODOS: no"), None);
        assert_eq!(match_line("-- TODO\t: tab"), Some((3, 7, TodoKind::Todo)));
        assert_eq!(match_line("-- éTODO: word"), None);
    }
}
