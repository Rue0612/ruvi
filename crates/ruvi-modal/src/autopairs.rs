//! Insert-mode auto pairs, a port of `nvim-autopairs` with its default setup.
//!
//! Rue's Neovim runs `require('nvim-autopairs').setup({})`, so this module
//! ports the plugin's default rules (`rules/basic.lua`), its conditions
//! (`conds.lua`) and the three insert-mode hooks: a typed pair character
//! (`autopairs_map` + `autopairs_afterquote`), `<BS>` (`autopairs_delete`) and
//! `<CR>` (`autopairs_cr`). The rule order, the Lua string helpers and the
//! byte-oriented positions follow the plugin exactly so the oracle tests in
//! `tests/oracle/autopairs.rs` can compare against the real plugin.

use crate::lua_pattern;

/// `ignored_next_char` default: no pair is added before these characters.
const IGNORED_NEXT_CHAR: &str = "[%w%%%'%[%\"%.%`%$]";

/// One rule condition (`conds.lua`). Each returns `Some(true)`, `Some(false)`
/// or `None` ("not decided"), like the Lua functions.
#[derive(Clone, Copy, Debug)]
enum Cond {
    /// `cond.none()`: always false.
    Never,
    NotAddQuoteInsideQuote,
    /// `cond.not_after_regex(regex)` with the default length 1.
    NotAfterRegex(&'static str),
    /// `cond.not_before_regex(regex, length)`; `None` = whole text before the cursor.
    NotBeforeRegex(&'static str, Option<i64>),
    NotAfterText(&'static str),
    AfterText(&'static str),
    IsBracketLine,
    IsBracketLineMove,
    IsBracketInQuote,
    MoveRight,
    TrippleChar(u8),
    /// Python string prefixes (`f'...'`, `b'...'`).
    PythonPrefix,
    /// Bash `"` inside `$(...)` / `${...}`.
    ShellSubstitution,
}

/// A rule's condition list. `None` stands for Lua's `nil`/`false` (never),
/// an empty list for `{}` (always).
type Conds = Option<Vec<Cond>>;

#[derive(Clone, Debug)]
struct Rule {
    start_pair: &'static str,
    end_pair: &'static str,
    key_map: &'static str,
    filetypes: Option<&'static [&'static str]>,
    not_filetypes: &'static [&'static str],
    is_regex: bool,
    is_undo: bool,
    pair_cond: Conds,
    move_cond: Conds,
    del_cond: Conds,
    cr_cond: Conds,
}

impl Rule {
    fn new(start: &'static str, end: &'static str) -> Self {
        Self {
            start_pair: start,
            end_pair: end,
            key_map: &start[start.len() - 1..],
            filetypes: None,
            not_filetypes: &[],
            is_regex: false,
            is_undo: false,
            pair_cond: Some(Vec::new()),
            move_cond: None,
            del_cond: Some(Vec::new()),
            cr_cond: Some(Vec::new()),
        }
    }

    fn ft(mut self, filetypes: &'static [&'static str]) -> Self {
        self.filetypes = Some(filetypes);
        self
    }

    fn not_ft(mut self, filetypes: &'static [&'static str]) -> Self {
        self.not_filetypes = filetypes;
        self
    }

    fn with_pair(mut self, cond: Cond) -> Self {
        self.pair_cond.get_or_insert_with(Vec::new).push(cond);
        self
    }

    fn with_pair_first(mut self, cond: Cond) -> Self {
        self.pair_cond.get_or_insert_with(Vec::new).insert(0, cond);
        self
    }

    fn with_move(mut self, cond: Cond) -> Self {
        self.move_cond.get_or_insert_with(Vec::new).push(cond);
        self
    }

    fn with_cr(mut self, cond: Cond) -> Self {
        self.cr_cond.get_or_insert_with(Vec::new).push(cond);
        self
    }

    /// `Rule:only_cr():use_regex(true)` (the key map is cleared by `use_regex`).
    fn only_cr_regex(mut self) -> Self {
        self.pair_cond = None;
        self.move_cond = None;
        self.del_cond = None;
        self.is_regex = true;
        self.key_map = "";
        self
    }

    /// `quote_creator` from `rules/basic.lua`.
    fn quote(start: &'static str, end: &'static str) -> Self {
        let mut rule = Self::new(start, end)
            .with_move(Cond::MoveRight)
            .with_pair(Cond::NotAddQuoteInsideQuote)
            .with_pair(Cond::NotAfterRegex(IGNORED_NEXT_CHAR));
        rule.is_undo = true;
        rule
    }

    /// `bracket_creator` from `rules/basic.lua`.
    fn bracket(start: &'static str, end: &'static str) -> Self {
        Self::quote(start, end)
            .with_pair(Cond::IsBracketLine)
            .with_move(Cond::IsBracketLineMove)
            .with_pair_first(Cond::IsBracketInQuote)
    }

    fn applies_to(&self, filetype: &str) -> bool {
        let included = self.filetypes.is_none_or(|fts| fts.contains(&filetype));
        included && !self.not_filetypes.contains(&filetype)
    }
}

const FENCE_FILETYPES: &[&str] = &[
    "markdown",
    "vimwiki",
    "rmarkdown",
    "rmd",
    "pandoc",
    "quarto",
    "typst",
    "gitcommit",
];
const FENCE_CR_FILETYPES: &[&str] = &[
    "markdown",
    "vimwiki",
    "rmarkdown",
    "rmd",
    "pandoc",
    "quarto",
    "typst",
];
const TAG_CR_FILETYPES: &[&str] = &[
    "heex",
    "html",
    "htmlangular",
    "htmldjango",
    "eruby",
    "php",
    "blade",
    "typescript",
    "typescriptreact",
    "javascript",
    "javascriptreact",
    "svelte",
    "vue",
    "xml",
    "rescript",
    "astro",
];
const SHELL_FILETYPES: &[&str] = &["bash", "sh"];

/// `rules/basic.lua` `setup()` with the default options.
fn basic_rules() -> Vec<Rule> {
    vec![
        Rule::new("<!--", "-->")
            .ft(&["html", "markdown"])
            .with_cr(Cond::Never),
        Rule::new("```", "```")
            .ft(FENCE_FILETYPES)
            .with_pair(Cond::TrippleChar(b'`')),
        Rule::new("```.*$", "```")
            .ft(FENCE_CR_FILETYPES)
            .only_cr_regex(),
        Rule::new("\"\"\"", "\"\"\"")
            .ft(&[
                "python", "elixir", "julia", "kotlin", "scala", "sbt", "toml",
            ])
            .with_pair(Cond::TrippleChar(b'"')),
        Rule::new("'''", "'''")
            .ft(&["python", "toml"])
            .with_pair(Cond::TrippleChar(b'\'')),
        Rule::quote("'", "'")
            .not_ft(&["rust", "nix"])
            .with_pair(Cond::PythonPrefix)
            .with_pair(Cond::NotBeforeRegex("%w", Some(1))),
        Rule::quote("'", "'")
            .ft(&["rust"])
            .with_pair(Cond::NotBeforeRegex("[%w<&]", Some(1)))
            .with_pair(Cond::NotAfterText(">")),
        Rule::new("''", "''")
            .ft(&["nix"])
            .with_move(Cond::AfterText("'")),
        Rule::quote("`", "`"),
        Rule::quote("\"", "\"").not_ft(&["vim", "bash", "sh"]),
        Rule::quote("\"", "\"")
            .ft(SHELL_FILETYPES)
            .with_pair_first(Cond::ShellSubstitution),
        Rule::quote("\"", "\"")
            .ft(&["vim"])
            .with_pair(Cond::NotBeforeRegex("^%s*$", None)),
        Rule::bracket("(", ")"),
        Rule::bracket("[", "]"),
        Rule::bracket("{", "}"),
        Rule::new(">[%w%s]*$", "^%s*</")
            .ft(TAG_CR_FILETYPES)
            .only_cr_regex(),
    ]
}

/// The rules for one filetype, in the plugin's order (`on_attach` sort).
fn rules_for(filetype: &str) -> Vec<Rule> {
    let mut rules: Vec<Rule> = basic_rules()
        .into_iter()
        .filter(|r| r.applies_to(filetype))
        .collect();
    rules.sort_by(|a, b| {
        let (sa, sb) = (a.start_pair.as_bytes(), b.start_pair.as_bytes());
        if sa == sb {
            a.key_map.len().cmp(&b.key_map.len())
        } else if sa.len() == sb.len() {
            sb[0].cmp(&sa[0])
        } else {
            sb.len().cmp(&sa.len())
        }
    });
    rules
}

/// Lua 5.1 `string.sub(s, i, j)`.
fn lua_sub(s: &[u8], i: i64, j: i64) -> &[u8] {
    let len = i64::try_from(s.len()).unwrap_or(i64::MAX);
    let rel = |p: i64| {
        let p = if p < 0 { p + len + 1 } else { p };
        p.max(0)
    };
    let start = rel(i).max(1);
    let end = rel(j).min(len);
    if start > end {
        return &[];
    }
    let (start, end) = (
        usize::try_from(start - 1).unwrap_or(0),
        usize::try_from(end).unwrap_or(0),
    );
    &s[start..end]
}

/// `utils.text_sub_char`.
fn text_sub_char(line: &[u8], start: i64, num: i64) -> &[u8] {
    let (mut start, mut finish) = (start, start);
    if num < 0 {
        start += num + 1;
    } else {
        finish = start + num - 1;
    }
    if start + finish < 0 {
        return &[];
    }
    lua_sub(line, start, finish)
}

/// `utils.text_cusor_line`.
fn text_cursor_line(
    line: &[u8],
    col: i64,
    prev_count: usize,
    next_count: usize,
    is_regex: bool,
) -> (&[u8], &[u8]) {
    let len = i64::try_from(line.len()).unwrap_or(i64::MAX);
    let (prev_count, next_count) = if is_regex {
        (col, len - col)
    } else {
        (
            i64::try_from(prev_count).unwrap_or(0),
            i64::try_from(next_count).unwrap_or(0),
        )
    };
    (
        text_sub_char(line, col, -prev_count),
        text_sub_char(line, col + 1, next_count),
    )
}

fn lua_match(s: &[u8], pat: &str) -> bool {
    lua_pattern::find(s, pat.as_bytes(), 1).is_some()
}

/// `utils.compare`.
fn compare(value: &str, text: &[u8], is_regex: bool) -> bool {
    (is_regex && lua_match(text, value)) || text == value.as_bytes()
}

fn is_quote(c: &[u8]) -> bool {
    matches!(c, b"'" | b"\"" | b"`")
}

fn is_bracket(c: &[u8]) -> bool {
    matches!(c, b"(" | b"[" | b"{" | b"<")
}

fn is_close_bracket(c: &[u8]) -> bool {
    matches!(c, b")" | b"]" | b"}" | b">")
}

/// `utils.is_in_quotes`: is byte position `pos` (1-based end) inside a quote?
fn is_in_quotes(line: &[u8], pos: i64, quote_type: Option<u8>, filetype: &str) -> bool {
    let mut result = false;
    let mut last_char = quote_type;
    let len = i64::try_from(line.len()).unwrap_or(i64::MAX);
    let mut idx: i64 = 0;
    while idx < len && idx < pos {
        idx += 1;
        let ch = lua_sub(line, idx, idx);
        let prev = lua_sub(line, idx - 1, idx - 1);
        if result && last_char.is_some_and(|q| ch == [q]) && prev != b"\\" {
            result = false;
            last_char = quote_type;
        } else if !result
            && is_quote(ch)
            && quote_type.is_none_or(|q| ch == [q])
            && !(ch == b"'"
                && lua_match(prev, "%w")
                && (filetype != "python" || lua_match(prev, "[^frbuFRBU]")))
        {
            last_char = Some(quote_type.unwrap_or(ch[0]));
            result = true;
        }
    }
    result
}

/// `utils.get_shell_substitution_content_before_pos`.
fn shell_substitution_before(line: &[u8], pos: i64) -> Option<&[u8]> {
    let mut i = pos;
    while i > 1 {
        let ch = lua_sub(line, i, i);
        if ch == b")" || ch == b"}" {
            return None;
        }
        let prev2 = lua_sub(line, i - 1, i);
        if prev2 == b"$(" || prev2 == b"${" {
            return Some(lua_sub(line, i + 1, pos));
        }
        i -= 1;
    }
    None
}

/// `CondOpts`: what a condition sees.
struct Opts<'a> {
    text: &'a [u8],
    line: &'a [u8],
    /// 1-based column (`cursor col + 1`).
    col: i64,
    ch: &'a [u8],
    next_char: &'a [u8],
    rule: &'a Rule,
    filetype: &'a str,
}

fn count_bracket_char(line: &[u8], open: &[u8], close: &[u8]) -> (usize, usize) {
    let (mut opens, mut closes) = (0, 0);
    for c in line {
        let c = std::slice::from_ref(c);
        if c == open {
            opens += 1;
        } else if c == close {
            closes += 1;
        }
    }
    (opens, closes)
}

fn brackets_balanced_around(line: &[u8], open: &[u8], close: &[u8], col: i64) -> bool {
    let mut balance = 0usize;
    for (i, c) in line.iter().enumerate() {
        let c = std::slice::from_ref(c);
        if c == open {
            balance += 1;
        } else if balance > 0 && c == close {
            balance -= 1;
            if col <= i64::try_from(i + 1).unwrap_or(i64::MAX) && balance == 0 {
                break;
            }
        }
    }
    balance == 0
}

fn eval(cond: Cond, o: &Opts<'_>) -> Option<bool> {
    match cond {
        Cond::Never => Some(false),
        Cond::NotAddQuoteInsideQuote => {
            (is_quote(o.ch) && is_in_quotes(o.text, o.col - 1, None, o.filetype)).then_some(false)
        }
        Cond::NotAfterRegex(re) => lua_match(text_sub_char(o.line, o.col, 1), re).then_some(false),
        Cond::NotBeforeRegex(re, len) => {
            let num = len.map_or(-o.col, |l| -l);
            lua_match(text_sub_char(o.line, o.col - 1, num), re).then_some(false)
        }
        Cond::NotAfterText(text) => {
            let n = i64::try_from(text.len()).unwrap_or(0);
            (text_sub_char(o.line, o.col, n) == text.as_bytes()).then_some(false)
        }
        Cond::AfterText(text) => {
            let n = i64::try_from(text.len()).unwrap_or(0);
            Some(text_sub_char(o.line, o.col, n) == text.as_bytes())
        }
        Cond::IsBracketLine => {
            let (start, end) = (o.rule.start_pair.as_bytes(), o.rule.end_pair.as_bytes());
            if is_bracket(o.ch) && (o.next_char == end || o.next_char == start) {
                let (opens, closes) = count_bracket_char(o.line, start, end);
                (opens != closes).then_some(false)
            } else {
                None
            }
        }
        Cond::IsBracketLineMove => {
            let end = o.rule.end_pair.as_bytes();
            (is_close_bracket(o.ch) && o.ch == end).then(|| {
                brackets_balanced_around(o.line, o.rule.start_pair.as_bytes(), o.ch, o.col)
            })
        }
        Cond::IsBracketInQuote => (is_bracket(o.ch)
            && is_quote(o.next_char)
            && is_in_quotes(o.line, o.col - 1, Some(o.next_char[0]), o.filetype))
        .then_some(true),
        Cond::MoveRight => {
            if o.next_char == o.ch {
                if is_close_bracket(o.ch) {
                    return None;
                }
                if is_quote(o.ch) {
                    let len = i64::try_from(o.line.len()).unwrap_or(i64::MAX);
                    if o.col == len || is_in_quotes(o.line, o.col - 1, Some(o.ch[0]), o.filetype) {
                        return None;
                    }
                }
            }
            Some(false)
        }
        Cond::TrippleChar(c) => {
            let before = text_sub_char(o.text, o.col - 1, -3);
            let after = text_sub_char(o.text, o.col - 1, 1);
            let triple = before == [c, c, c] && after == [c];
            let double = before == [c, c] && o.next_char.first() == Some(&c);
            (triple || double).then_some(false)
        }
        Cond::PythonPrefix => {
            let prev = text_sub_char(o.line, o.col - 1, 1);
            (o.filetype == "python" && lua_match(prev, "[frbuFRBU]")).then_some(true)
        }
        Cond::ShellSubstitution => shell_substitution_before(o.text, o.col - 1).map(|s| {
            !is_in_quotes(
                s,
                i64::try_from(s.len()).unwrap_or(0),
                Some(b'"'),
                o.filetype,
            )
        }),
    }
}

/// `can_do`: first decided condition wins; all undecided means yes.
fn can_do(conds: &Conds, o: &Opts<'_>) -> bool {
    conds
        .as_ref()
        .is_some_and(|list| list.iter().find_map(|&c| eval(c, o)).unwrap_or(true))
}

/// What a typed character turns into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CharEdit {
    /// No rule matched: insert the character as usual.
    Plain,
    /// Skip over the closing text: move right `n` bytes, insert nothing.
    MoveRight(usize),
    /// Insert `text` and leave the cursor `back` bytes before its end.
    Pair {
        text: String,
        back: usize,
        break_undo: bool,
    },
    /// Insert the character, then `end_pair` at byte `at` of the new line
    /// (`(|"abc"` becomes `(|"abc")`).
    AfterQuote { end_pair: &'static str, at: usize },
}

/// Is `ch` one of the keys the plugin maps in Insert mode for `filetype`?
fn is_mapped(rules: &[Rule], ch: &str) -> bool {
    rules.iter().any(|r| {
        if r.is_regex {
            return false;
        }
        let end_key = &r.end_pair[..1];
        r.key_map == ch || (r.move_cond.is_some() && end_key == ch)
    })
}

/// `autopairs_map`: `line` is the cursor line without its newline, `col` the
/// cursor's byte column.
pub(crate) fn on_char(line: &str, col: usize, ch: char, filetype: &str) -> CharEdit {
    let rules = rules_for(filetype);
    let mut buf = [0u8; 4];
    let ch_str: &str = ch.encode_utf8(&mut buf);
    if !is_mapped(&rules, ch_str) {
        return CharEdit::Plain;
    }
    let line_b = line.as_bytes();
    let col_i = i64::try_from(col).unwrap_or(0);
    let mut new_text = Vec::with_capacity(line_b.len() + 4);
    new_text.extend_from_slice(&line_b[..col]);
    new_text.extend_from_slice(ch_str.as_bytes());
    new_text.extend_from_slice(&line_b[col..]);

    for rule in &rules {
        let add_char = i64::try_from(rule.key_map.len()).unwrap_or(0);
        let (prev_char, next_char) = text_cursor_line(
            &new_text,
            col_i + add_char,
            rule.start_pair.len(),
            rule.end_pair.len(),
            rule.is_regex,
        );
        let opts = Opts {
            text: &new_text,
            line: line_b,
            col: col_i + 1,
            ch: ch_str.as_bytes(),
            next_char,
            rule,
            filetype,
        };
        let matches_rule = rule.end_pair == ch_str || rule.key_map == ch_str;
        if matches_rule
            && compare(rule.end_pair, next_char, rule.is_regex)
            && can_do(&rule.move_cond, &opts)
        {
            return CharEdit::MoveRight(rule.end_pair.len());
        }
        if rule.key_map == ch_str
            && compare(rule.start_pair, prev_char, rule.is_regex)
            && can_do(&rule.pair_cond, &opts)
        {
            return CharEdit::Pair {
                text: format!("{ch_str}{}", rule.end_pair),
                back: rule.end_pair.len(),
                break_undo: rule.is_undo,
            };
        }
    }
    after_quote(&rules, &new_text, col_i, filetype)
}

/// `autopairs_afterquote`: `(` typed right before a closed string at the end
/// of the line wraps the string.
fn after_quote(rules: &[Rule], line: &[u8], col: i64, filetype: &str) -> CharEdit {
    let (prev_char, next_char) = text_cursor_line(line, col + 1, 1, 1, false);
    if !(is_bracket(prev_char)
        && is_quote(next_char)
        && !is_in_quotes(line, col, Some(next_char[0]), filetype))
    {
        return CharEdit::Plain;
    }
    let len = i64::try_from(line.len()).unwrap_or(i64::MAX);
    let (mut count, mut index) = (0, 0i64);
    let mut prev_slash = false;
    let mut char_end: &[u8] = &[];
    let mut i = col;
    while i <= len {
        let c = lua_sub(line, i, i);
        if !prev_slash && c == next_char {
            count += 1;
            char_end = lua_sub(line, i + 1, i + 1);
            index = i;
        }
        prev_slash = c == b"\\";
        i += 1;
    }
    if count == 2 && index >= len - 2 {
        for rule in rules {
            if rule.start_pair.as_bytes() == prev_char && char_end != rule.end_pair.as_bytes() {
                return CharEdit::AfterQuote {
                    end_pair: rule.end_pair,
                    at: usize::try_from(index).unwrap_or(0),
                };
            }
        }
    }
    CharEdit::Plain
}

/// `autopairs_delete` for `<BS>`: bytes to delete before and after the cursor.
pub(crate) fn on_backspace(line: &str, col: usize, filetype: &str) -> Option<(usize, usize)> {
    let line_b = line.as_bytes();
    let col_i = i64::try_from(col).unwrap_or(0);
    for rule in &rules_for(filetype) {
        let (prev_char, next_char) = text_cursor_line(
            line_b,
            col_i,
            rule.start_pair.len(),
            rule.end_pair.len(),
            rule.is_regex,
        );
        let opts = Opts {
            text: line_b,
            line: line_b,
            col: col_i,
            ch: &[],
            next_char,
            rule,
            filetype,
        };
        if compare(rule.start_pair, prev_char, rule.is_regex)
            && compare(rule.end_pair, next_char, rule.is_regex)
            && can_do(&rule.del_cond, &opts)
        {
            return Some((
                rule.start_pair.chars().count(),
                rule.end_pair.chars().count(),
            ));
        }
    }
    None
}

/// `autopairs_cr`: does `<CR>` split a pair here? Returns whether the new
/// middle line gets one more indent level (bracket pairs).
pub(crate) fn on_enter(line: &str, col: usize, filetype: &str) -> Option<bool> {
    let line_b = line.as_bytes();
    let col_i = i64::try_from(col).unwrap_or(0);
    for rule in &rules_for(filetype) {
        let (prev_char, next_char) = text_cursor_line(
            line_b,
            col_i,
            rule.start_pair.len(),
            rule.end_pair.len(),
            rule.is_regex,
        );
        let opts = Opts {
            text: line_b,
            line: line_b,
            col: col_i,
            ch: &[],
            next_char,
            rule,
            filetype,
        };
        if compare(rule.start_pair, prev_char, rule.is_regex)
            && compare(rule.end_pair, next_char, rule.is_regex)
            && can_do(&rule.cr_cond, &opts)
        {
            let opens_block = !rule.is_regex
                && matches!(rule.start_pair.as_bytes().last(), Some(b'(' | b'[' | b'{'));
            return Some(opens_block);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_sub_follows_lua() {
        assert_eq!(lua_sub(b"hello", 0, 0), b"");
        assert_eq!(lua_sub(b"hello", 2, 3), b"el");
        assert_eq!(lua_sub(b"hello", -3, -1), b"llo");
        assert_eq!(text_sub_char(b"aa'' aaa", 3, -1), b"'");
    }

    #[test]
    fn rules_are_sorted_like_the_plugin() {
        let starts: Vec<_> = rules_for("python").iter().map(|r| r.start_pair).collect();
        assert_eq!(starts, ["'''", "\"\"\"", "{", "`", "[", "(", "'", "\""]);
    }

    #[test]
    fn brackets_pair_and_skip() {
        assert_eq!(
            on_char("", 0, '(', "rust"),
            CharEdit::Pair {
                text: "()".into(),
                back: 1,
                break_undo: true
            }
        );
        assert_eq!(on_char("()", 1, ')', "rust"), CharEdit::MoveRight(1));
        assert_eq!(on_char("foo", 0, '(', "rust"), CharEdit::Plain);
        assert_eq!(on_char("ab", 0, 'x', "rust"), CharEdit::Plain);
    }
}
