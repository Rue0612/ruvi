//! Indentation detection, a port of `guess-indent.nvim` (default setup).
//!
//! Rue's Neovim runs `guess-indent.nvim`: when a file is read it looks at up
//! to 1028 lines, decides between tabs and spaces (and the space width) and
//! sets `expandtab`, `shiftwidth` and `tabstop` for the buffer, unless
//! `.editorconfig` already sets the indentation. [`guess_indent`] is the
//! plugin's `guess_from_buffer` heuristic, line for line.

use std::collections::BTreeMap;

use crate::buffer::Buffer;
use crate::editor::WindowOptions;

/// Lines the plugin reads at most.
const MAX_LINES: usize = 1028;

/// Detected indentation style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuessedIndent {
    /// Hard tabs.
    Tabs,
    /// Spaces, this many per level.
    Spaces(u8),
}

/// Lua's `%s` class (C locale `isspace`).
const fn is_lua_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// `is_comment_inline`: `//`, `#`, `--`, `%` or `;` at the start.
fn is_comment_inline(s: &[u8]) -> bool {
    s.starts_with(b"//")
        || s.starts_with(b"#")
        || s.starts_with(b"--")
        || s.starts_with(b"%")
        || s.starts_with(b";")
}

/// `is_comment_block_start`: the text that closes the block comment.
fn comment_block_end(s: &[u8]) -> Option<&'static [u8]> {
    if s.starts_with(b"/*") {
        Some(b"*/")
    } else if s.starts_with(b"<!--") {
        Some(b"-->")
    } else {
        None
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `^%s*public:` and friends (Google C++ access specifiers).
fn is_cpp_access_specifier(line: &[u8]) -> bool {
    let start = line
        .iter()
        .position(|&b| !is_lua_space(b))
        .unwrap_or(line.len());
    let rest = &line[start..];
    rest.starts_with(b"public:") || rest.starts_with(b"private:") || rest.starts_with(b"protected:")
}

/// Guesses the indentation of `lines` (without line endings), like
/// `require('guess-indent').guess_from_buffer()`. `None` when there is no
/// clear answer.
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub fn guess_indent<'a, I>(lines: I, filetype: &str) -> Option<GuessedIndent>
where
    I: IntoIterator<Item = &'a [u8]>,
{
    let mut space_lines = 0usize;
    let mut tab_lines = 0usize;
    let mut last_space_count = 0usize;
    let mut last_tab_count = 0usize;
    let mut spaces: BTreeMap<usize, usize> = BTreeMap::new();
    let mut relative: BTreeMap<usize, usize> = BTreeMap::new();
    let mut stack: Vec<usize> = vec![0];
    let mut multiline_end: Option<&'static [u8]> = None;

    'lines: for line in lines.into_iter().take(MAX_LINES) {
        if line.iter().all(|&b| is_lua_space(b)) {
            continue;
        }
        if let Some(end) = multiline_end {
            if contains(line, end) {
                multiline_end = None;
            }
            continue;
        }
        if filetype == "cpp" && is_cpp_access_specifier(line) {
            continue;
        }

        let (mut space_count, mut tab_count) = (0usize, 0usize);
        for (idx, &b) in line.iter().take(72).enumerate() {
            match b {
                b' ' => space_count += 1,
                b'\t' => tab_count += 1,
                _ => {
                    if idx != 0 && b.is_ascii_alphanumeric() {
                        break;
                    }
                    let sub = &line[idx..line.len().min(idx + 10)];
                    if is_comment_inline(sub) {
                        continue 'lines;
                    }
                    multiline_end = comment_block_end(sub);
                    if let Some(end) = multiline_end {
                        if contains(line, end) {
                            multiline_end = None;
                        }
                        continue 'lines;
                    }
                    break;
                }
            }
        }

        if tab_count != 0 && space_count == 0 && last_space_count == 0 {
            tab_lines += 1;
        }

        if space_count != 0 && tab_count == 0 && last_tab_count == 0 {
            *spaces.entry(space_count).or_default() += 1;

            let mut last_popped = space_count;
            while stack.last().is_some_and(|&top| top > space_count) {
                last_popped = stack.pop().unwrap_or(0);
            }
            let top = stack.last().copied().unwrap_or(0);
            let prev_indent = if top == space_count {
                stack.len().checked_sub(2).map_or(0, |i| stack[i])
            } else {
                stack.push(space_count);
                top
            };

            let delta = space_count - prev_indent;
            *relative.entry(delta).or_default() += 1;
            space_lines += 1;

            let deindent = last_popped - space_count;
            if deindent != 0 {
                *relative.entry(deindent).or_default() += 1;
            }
        }

        if space_count == 0 && tab_count == 0 {
            stack = vec![0];
        }

        last_space_count = space_count;
        last_tab_count = tab_count;

        if space_lines.abs_diff(tab_lines) >= 128 {
            break;
        }
    }

    if tab_lines > space_lines && tab_lines > 0 {
        return Some(GuessedIndent::Tabs);
    }
    if space_lines == 0 {
        return None;
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "heuristic indentation scoring only needs approximate float precision"
    )]
    let total = space_lines as f64;
    let mut max_score = -1.0f64;
    let mut max_spaces = 4usize;
    for (&n, &rel_count) in &relative {
        #[expect(
            clippy::cast_precision_loss,
            reason = "heuristic indentation scoring only needs approximate float precision"
        )]
        let log_n = (n as f64).ln();
        #[expect(
            clippy::cast_precision_loss,
            reason = "heuristic indentation scoring only needs approximate float precision"
        )]
        let mut score = rel_count as f64 / total;
        for (&abs, &abs_count) in &spaces {
            if abs % n == 0 {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "heuristic indentation scoring only needs approximate float precision"
                )]
                let weight = log_n / ((abs + 1) as f64).ln();
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "heuristic indentation scoring only needs approximate float precision"
                )]
                let share = abs_count as f64 / total;
                score += share * weight;
            }
        }
        if n > 8 {
            score -= 1.0;
        }
        if score > max_score {
            max_score = score;
            max_spaces = n;
        }
    }

    if max_score < 0.75 {
        return None;
    }
    u8::try_from(max_spaces).ok().map(GuessedIndent::Spaces)
}

/// Guesses the indentation of `buf`'s text (see [`guess_indent`]).
#[must_use]
pub fn guess_buffer_indent(buf: &Buffer, filetype: &str) -> Option<GuessedIndent> {
    let rope = buf.rope();
    let lines: Vec<Vec<u8>> = rope
        .lines()
        .take(MAX_LINES)
        .map(|l| {
            let mut bytes: Vec<u8> = l.bytes().collect();
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
                if bytes.last() == Some(&b'\r') {
                    bytes.pop();
                }
            }
            bytes
        })
        .collect();
    guess_indent(lines.iter().map(Vec::as_slice), filetype)
}

/// Applies a guess like the plugin's default `on_tab_options` /
/// `on_space_options`: tabs set `expandtab` off; spaces set `expandtab` on
/// and `shiftwidth` and `tabstop` to the detected width.
pub fn apply_guessed_indent(guess: GuessedIndent, win_opts: &mut WindowOptions, buf: &mut Buffer) {
    match guess {
        GuessedIndent::Tabs => buf.options_mut().expandtab = false,
        GuessedIndent::Spaces(n) => {
            let n = n.clamp(1, 64);
            let opts = buf.options_mut();
            opts.expandtab = true;
            opts.shiftwidth = n;
            opts.tab_width = Some(n);
            win_opts.tabstop = n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guess(text: &str) -> Option<GuessedIndent> {
        guess_indent(text.lines().map(str::as_bytes), "")
    }

    #[test]
    fn detects_spaces_tabs_and_nothing() {
        assert_eq!(
            guess("fn a() {\n    let x = 1;\n    if x {\n        y();\n    }\n}\n"),
            Some(GuessedIndent::Spaces(4))
        );
        assert_eq!(
            guess("a:\n  b:\n    c: 1\n  d: 2\n"),
            Some(GuessedIndent::Spaces(2))
        );
        assert_eq!(
            guess("int main() {\n\tint x;\n\tif (x) {\n\t\ty();\n\t}\n}\n"),
            Some(GuessedIndent::Tabs)
        );
        assert_eq!(guess("plain\ntext\n"), None);
    }

    #[test]
    fn comments_are_skipped() {
        assert_eq!(
            guess("/*\n * doc\n * more\n */\nfn a() {\n  x();\n}\n"),
            Some(GuessedIndent::Spaces(2))
        );
    }
}
