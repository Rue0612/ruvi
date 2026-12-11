//! Indent guides, a port of `indent-blankline.nvim` (ibl v3, default setup).
//!
//! Rue's Neovim draws ibl's `▎` guides on every indentation level, also
//! across blank lines. [`compute`] ports ibl's `indent.get` and the per-line
//! loop of `ibl.refresh` (blank-line interpolation, the `}`/`]`/`)`/`end`
//! trail, smart indent cap, `remove_blankline_trail`) and [`cells`] its
//! character map, so a window can draw the same overlay. Positions are
//! display columns from the start of the line.

/// What one display cell of leading whitespace is (`ibl.indent.whitespace`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whitespace {
    /// First cell of a tab wider than one cell.
    TabStart,
    /// A one-cell tab.
    TabStartSingle,
    /// Middle cell of a tab.
    TabFill,
    /// Last cell of a tab.
    TabEnd,
    /// A space that is not an indent level.
    Space,
    /// A space on an indent level (a guide).
    Indent,
}

impl Whitespace {
    /// `indent.is_indent`: does this cell carry a guide?
    #[must_use]
    pub const fn is_indent(self) -> bool {
        matches!(self, Self::Indent | Self::TabStart | Self::TabStartSingle)
    }

    const fn is_space_indent(self) -> bool {
        matches!(self, Self::Indent | Self::Space)
    }
}

/// Indentation options ibl reads from the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndentOptions {
    /// `shiftwidth` (`0` follows `tabstop`).
    pub shiftwidth: usize,
    /// `tabstop`.
    pub tabstop: usize,
    /// `indent.smart_indent_cap` (`true`).
    pub smart_indent_cap: bool,
}

#[derive(Clone, Debug, Default)]
struct IndentState {
    cap: bool,
    stack: Vec<usize>,
}

/// Lua's `%s` (C `isspace`).
const fn is_lua_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// `utils.get_whitespace`: the leading `%s+` run.
fn leading_whitespace(line: &str) -> &str {
    let n = line.bytes().take_while(|&b| is_lua_space(b)).count();
    &line[..n]
}

/// `utils.has_end`: `^\s*\(}\|]\|)\|end\)` (Vim's `\s` is space or tab).
fn has_end(line: &str) -> bool {
    let rest = line.trim_start_matches([' ', '\t']);
    rest.starts_with('}')
        || rest.starts_with(']')
        || rest.starts_with(')')
        || rest.starts_with("end")
}

/// `indent.get`.
fn indent_get(
    whitespace: &str,
    opts: IndentOptions,
    whitespace_only: bool,
    state: &mut Option<IndentState>,
) -> Vec<Whitespace> {
    let mut smart_indent_cap = opts.smart_indent_cap;
    let st = state.get_or_insert_with(|| {
        smart_indent_cap = false;
        IndentState::default()
    });
    let tabstop = opts.tabstop.max(1);
    let shiftwidth = if opts.shiftwidth == 0 {
        tabstop
    } else {
        opts.shiftwidth
    };
    let (mut spaces, mut spaces_since_last_tab, mut tabs, mut extra) =
        (0usize, 0usize, 0usize, 0usize);
    let mut indent_cap = st.stack.last().copied().unwrap_or(0);
    if st.cap {
        indent_cap = st.stack.first().copied().unwrap_or(0);
        st.cap = false;
    }
    let mut out = Vec::new();

    for ch in whitespace.chars() {
        if ch == '\t' {
            let used = i64::try_from(spaces_since_last_tab + extra).unwrap_or(0);
            let ts = i64::try_from(tabstop).unwrap_or(1);
            let tab_width = usize::try_from(ts - (used - ts).rem_euclid(ts)).unwrap_or(1);
            tabs += tab_width;
            out.push(if tab_width == 1 {
                Whitespace::TabStartSingle
            } else {
                Whitespace::TabStart
            });
            for i in 2..=tab_width {
                out.push(if i == tab_width {
                    Whitespace::TabEnd
                } else {
                    Whitespace::TabFill
                });
            }
            spaces_since_last_tab = 0;
        } else {
            let modulo = (spaces + tabs + extra) % shiftwidth;
            if st.stack.contains(&(spaces + tabs)) {
                out.push(Whitespace::Indent);
                extra += modulo;
            } else if modulo == 0 {
                if out.len() < indent_cap || !smart_indent_cap {
                    out.push(Whitespace::Indent);
                    extra += modulo;
                } else {
                    st.cap = true;
                    out.push(Whitespace::Space);
                }
            } else {
                out.push(Whitespace::Space);
            }
            spaces += 1;
            spaces_since_last_tab += 1;
        }
    }

    let width = spaces + tabs;
    st.stack.retain(|&a| a < width);
    if !whitespace_only {
        st.stack.push(width);
    }
    out
}

/// One computed line: its cells and what kind of line it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuideLine {
    /// One entry per display cell of the (possibly interpolated) indentation.
    pub cells: Vec<Whitespace>,
    /// The line is empty (cells come from the next non-blank line).
    pub blank: bool,
    /// The line holds only whitespace.
    pub whitespace_only: bool,
}

/// Runs ibl's per-line loop over `lines` (the viewport plus ibl's margin),
/// returning one [`GuideLine`] per input line.
#[must_use]
pub fn compute(lines: &[&str], opts: IndentOptions) -> Vec<GuideLine> {
    let mut state: Option<IndentState> = None;
    let mut next_tbl: Vec<Whitespace> = Vec::new();
    let mut empty_counter = 0usize;
    let mut last_tbl: Vec<Whitespace> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());

    for (i, &line) in lines.iter().enumerate() {
        let whitespace = leading_whitespace(line);
        let blank = line.is_empty();
        let whitespace_only = !blank && line == whitespace;

        let mut tbl = if !blank {
            indent_get(whitespace, opts, whitespace_only, &mut state)
        } else if empty_counter > 0 {
            empty_counter -= 1;
            next_tbl.clone()
        } else {
            let tbl = if i + 1 == lines.len() {
                Vec::new()
            } else {
                let mut j = i + 1;
                while j + 1 < lines.len() && lines[j].is_empty() {
                    empty_counter += 1;
                    j += 1;
                }
                let mut tbl = indent_get(
                    leading_whitespace(lines[j]),
                    opts,
                    whitespace_only,
                    &mut state,
                );
                if has_end(lines[j]) {
                    let top = state
                        .as_ref()
                        .and_then(|s| s.stack.last().copied())
                        .unwrap_or(0);
                    if let Some(&trail) = last_tbl.get(top) {
                        tbl.push(trail);
                    } else if let Some(&trail_ws) = top.checked_sub(1).and_then(|k| last_tbl.get(k))
                    {
                        tbl.push(if trail_ws.is_space_indent() {
                            Whitespace::Indent
                        } else {
                            Whitespace::TabStart
                        });
                    }
                }
                tbl
            };
            next_tbl.clone_from(&tbl);
            tbl
        };

        if blank {
            while tbl.last().is_some_and(|w| !w.is_indent()) {
                tbl.pop();
            }
        }
        last_tbl.clone_from(&tbl);
        out.push(GuideLine {
            cells: tbl,
            blank,
            whitespace_only,
        });
    }
    out
}

/// The characters ibl draws (`virt_text.get_char_map` with the default
/// `indent.char`), for a window's `list` / `listchars` setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuideChars {
    /// `indent.char` (`▎`).
    pub indent: char,
    /// `listchars` tab characters when `list` is on: first, fill and an
    /// optional last one.
    pub tab: Option<(char, char, Option<char>)>,
    /// `listchars` `trail` when `list` is on.
    pub trail: Option<char>,
}

/// One drawn cell: its character and whether it takes the guide color
/// (`IblIndent`) rather than the whitespace color (`IblWhitespace`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuideCell {
    /// Character drawn over the cell.
    pub ch: char,
    /// Drawn with the guide color.
    pub indent: bool,
}

/// Turns a [`GuideLine`] into drawn cells (`virt_text.get`).
#[must_use]
pub fn cells(line: &GuideLine, chars: GuideChars) -> Vec<GuideCell> {
    let (tab_start, tab_fill, tab_end) = match chars.tab {
        Some((s, f, e)) => (Some(s), f, e),
        None => (None, ' ', None),
    };
    line.cells
        .iter()
        .map(|&ws| {
            let ch = match ws {
                Whitespace::TabStart => tab_start.unwrap_or(chars.indent),
                Whitespace::TabStartSingle => tab_end.or(tab_start).unwrap_or(chars.indent),
                Whitespace::TabFill => {
                    if line.blank {
                        ' '
                    } else {
                        tab_fill
                    }
                }
                Whitespace::TabEnd => {
                    if line.blank {
                        ' '
                    } else {
                        tab_end.unwrap_or(tab_fill)
                    }
                }
                Whitespace::Space => {
                    if !line.blank && line.whitespace_only {
                        chars.trail.unwrap_or(' ')
                    } else {
                        ' '
                    }
                }
                Whitespace::Indent => chars.indent,
            };
            GuideCell {
                ch,
                indent: ws.is_indent(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTS: IndentOptions = IndentOptions {
        shiftwidth: 4,
        tabstop: 8,
        smart_indent_cap: true,
    };

    fn render(text: &str) -> Vec<String> {
        let lines: Vec<&str> = text.split('\n').collect();
        let chars = GuideChars {
            indent: '|',
            tab: None,
            trail: None,
        };
        compute(&lines, OPTS)
            .iter()
            .map(|l| cells(l, chars).iter().map(|c| c.ch).collect())
            .collect()
    }

    #[test]
    fn guides_follow_levels_and_cross_blank_lines() {
        assert_eq!(
            render("fn a() {\n    if x {\n        y();\n\n    }\n}"),
            ["", "|   ", "|   |   ", "|   |", "|   ", ""]
        );
    }
}
