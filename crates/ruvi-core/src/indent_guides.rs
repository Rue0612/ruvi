//! Indent guides, a port of `indent-blankline.nvim` (ibl v3, default setup).
//!
//! Rue's Neovim draws ibl's `▎` guides on every indentation level, also
//! across blank lines, and colors the guide of the tree-sitter scope around
//! the cursor. [`compute`] ports ibl's `indent.get`, the per-line loop of
//! `ibl.refresh` (blank-line interpolation, the `}`/`]`/`)`/`end` trail,
//! smart indent cap, `remove_blankline_trail`, the scope guide and
//! underlines) and its character map, so a window can draw the same
//! overlay. Positions are display columns from the start of the line.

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

/// The tree-sitter scope around the cursor (ibl's `scope`), in buffer
/// coordinates: rows are 0-based, `end_col` is an exclusive byte column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    /// First row of the scope node.
    pub start_row: usize,
    /// Last row of the scope node.
    pub end_row: usize,
    /// Byte column where the scope node ends on `end_row`.
    pub end_col: usize,
    /// Text of `start_row` (it may lie outside the computed lines).
    pub start_line: String,
    /// Text of `end_row`.
    pub end_line: String,
}

/// Where the scope guide sits, derived from the scope's first and last
/// lines (`refresh`: the smaller of their whitespace tables).
struct ScopeGuide {
    start_row: usize,
    end_row: usize,
    end_col: usize,
    /// `scope_col_start_single`: cell index of the scope guide.
    col: usize,
    /// `scope_col_start`: byte length of that line's leading whitespace.
    byte_col: usize,
}

impl ScopeGuide {
    fn new(scope: &Scope, opts: IndentOptions) -> Self {
        let ws_start = leading_whitespace(&scope.start_line);
        let ws_end = leading_whitespace(&scope.end_line);
        let tbl_start = indent_get(ws_start, opts, false, &mut None);
        let tbl_end = indent_get(ws_end, opts, false, &mut None);
        let (ws, tbl) = if tbl_end.len() < tbl_start.len() {
            (ws_end, tbl_end)
        } else {
            (ws_start, tbl_start)
        };
        Self {
            start_row: scope.start_row,
            end_row: scope.end_row,
            end_col: scope.end_col,
            col: tbl.len(),
            byte_col: ws.len(),
        }
    }
}

/// Runs ibl's per-line loop over `lines` (the viewport plus ibl's margin),
/// returning one [`GuideLine`] per input line. Scope rows get the scope
/// guide forced in, like ibl does before drawing.
fn compute_lines(
    lines: &[&str],
    first_row: usize,
    opts: IndentOptions,
    scope: Option<&ScopeGuide>,
) -> Vec<GuideLine> {
    let mut state: Option<IndentState> = None;
    let mut next_tbl: Vec<Whitespace> = Vec::new();
    let mut empty_counter = 0usize;
    let mut last_tbl: Vec<Whitespace> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());

    for (i, &line) in lines.iter().enumerate() {
        let row = first_row + i;
        let whitespace = leading_whitespace(line);
        let blank = line.is_empty();
        let whitespace_only = !blank && line == whitespace;

        let mut tbl = if !blank {
            indent_get(whitespace, opts, whitespace_only, &mut state)
        } else if empty_counter > 0 {
            empty_counter -= 1;
            next_tbl.clone()
        } else if i + 1 == lines.len() {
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
                } else if let Some(&trail_ws) = top.checked_sub(1).and_then(|k| last_tbl.get(k)) {
                    tbl.push(if trail_ws.is_space_indent() {
                        Whitespace::Indent
                    } else {
                        Whitespace::TabStart
                    });
                }
            }
            tbl
        };

        if let Some(sg) = scope
            && (sg.start_row..=sg.end_row).contains(&row)
            && (tbl.len() > sg.col || blank)
            && !tbl.get(sg.col).is_some_and(|w| w.is_indent())
        {
            let reference = tbl.get(sg.col).or_else(|| last_tbl.get(sg.col)).copied();
            if let Some(reference) = reference {
                if tbl.len() <= sg.col {
                    tbl.resize(sg.col + 1, Whitespace::Space);
                }
                tbl[sg.col] = if reference.is_space_indent() {
                    Whitespace::Indent
                } else {
                    Whitespace::TabStart
                };
            }
        }

        if blank {
            while tbl.last().is_some_and(|w| !w.is_indent()) {
                tbl.pop();
            }
            // Consecutive blank lines share one table in ibl, so edits made
            // here carry over to the next blank line.
            next_tbl.clone_from(&tbl);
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

/// Which color a drawn cell takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideColor {
    /// `IblWhitespace` (the `listchars` color).
    Whitespace,
    /// `IblIndent`: a guide.
    Indent,
    /// `IblScope`: the guide of the scope around the cursor.
    Scope,
}

/// One drawn cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuideCell {
    /// Character drawn over the cell.
    pub ch: char,
    /// Its color.
    pub color: GuideColor,
    /// Underlined in the scope color (first and last line of the scope).
    pub underline: bool,
}

/// What to draw on one row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuideRow {
    /// Cells drawn from display column 0.
    pub cells: Vec<GuideCell>,
    /// Byte ranges of the line's text underlined in the scope color.
    pub underlines: Vec<(usize, usize)>,
}

fn char_for(ws: Whitespace, line: &GuideLine, chars: GuideChars) -> char {
    let (tab_start, tab_fill, tab_end) = match chars.tab {
        Some((s, f, e)) => (Some(s), f, e),
        None => (None, ' ', None),
    };
    match ws {
        Whitespace::TabStart => tab_start.unwrap_or(chars.indent),
        Whitespace::TabStartSingle => tab_end.or(tab_start).unwrap_or(chars.indent),
        Whitespace::TabFill if line.blank => ' ',
        Whitespace::TabFill => tab_fill,
        Whitespace::TabEnd if line.blank => ' ',
        Whitespace::TabEnd => tab_end.unwrap_or(tab_fill),
        Whitespace::Space if !line.blank && line.whitespace_only => chars.trail.unwrap_or(' '),
        Whitespace::Space => ' ',
        Whitespace::Indent => chars.indent,
    }
}

/// Computes what to draw on `lines`, the buffer rows from `first_row` on
/// (ibl's refresh: virtual text plus the scope underlines).
#[must_use]
pub fn compute(
    lines: &[&str],
    first_row: usize,
    opts: IndentOptions,
    chars: GuideChars,
    scope: Option<&Scope>,
) -> Vec<GuideRow> {
    let guide = scope.map(|s| ScopeGuide::new(s, opts));
    let computed = compute_lines(lines, first_row, opts, guide.as_ref());
    computed
        .iter()
        .zip(lines)
        .enumerate()
        .map(|(i, (line, text))| {
            let row = first_row + i;
            let (active, at_start, at_end) = guide.as_ref().map_or((false, false, false), |g| {
                (
                    (g.start_row..=g.end_row).contains(&row),
                    row == g.start_row,
                    row == g.end_row,
                )
            });
            let edge = at_start || at_end;
            let sc = guide.as_ref().map_or(usize::MAX, |g| g.col);
            let cells = line
                .cells
                .iter()
                .enumerate()
                .map(|(idx, &ws)| {
                    let mut color = if ws.is_indent() {
                        GuideColor::Indent
                    } else {
                        GuideColor::Whitespace
                    };
                    let mut underline = active && edge && idx > sc;
                    if active && idx == sc {
                        if !at_start {
                            color = GuideColor::Scope;
                        }
                        underline |= edge;
                    }
                    GuideCell {
                        ch: char_for(ws, line, chars),
                        color,
                        underline,
                    }
                })
                .collect();
            let mut underlines = Vec::new();
            if let Some(g) = guide.as_ref() {
                if at_start {
                    underlines.push((leading_whitespace(text).len(), text.len()));
                }
                if at_end && line.cells.len() > g.col {
                    underlines.push((g.byte_col, g.end_col));
                }
            }
            GuideRow { cells, underlines }
        })
        .collect()
}

/// Tree-sitter node types that make a scope, per language
/// (`ibl/scope_languages.lua`, from nvim-treesitter's `locals` queries).
#[must_use]
pub fn scope_node_types(language: &str) -> Option<&'static [&'static str]> {
    SCOPE_NODE_TYPES
        .binary_search_by(|(lang, _)| lang.cmp(&language))
        .ok()
        .map(|i| SCOPE_NODE_TYPES[i].1)
}

/// Node types never used as a scope (`scope.exclude.node_type` default).
#[must_use]
pub fn excluded_scope_node(language: &str, node_type: &str) -> bool {
    matches!(node_type, "source_file" | "program")
        || (language == "lua" && node_type == "chunk")
        || (language == "python" && node_type == "module")
}

// Generated from ibl/scope_languages.lua (indent-blankline.nvim master 241f445).
pub(crate) const SCOPE_NODE_TYPES: &[(&str, &[&str])] = &[
    (
        "ada",
        &[
            "compilation",
            "package_declaration",
            "package_body",
            "subprogram_declaration",
            "subprogram_body",
            "block_statement",
        ],
    ),
    ("angular", &["element"]),
    (
        "arduino",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
            "class_specifier",
            "template_declaration",
            "body",
            "template_function",
            "template_method",
            "function_declarator",
            "lambda_expression",
            "catch_clause",
            "requires_expression",
        ],
    ),
    ("astro", &["element"]),
    ("bash", &["function_definition"]),
    ("bass", &["list", "scope", "cons"]),
    (
        "bicep",
        &[
            "infrastructure",
            "call_expression",
            "lambda_expression",
            "subscript_expression",
            "if_statement",
            "for_statement",
            "array",
            "object",
            "interpolation",
        ],
    ),
    (
        "bitbake",
        &[
            "python_function_definition",
            "dictionary_comprehension",
            "list_comprehension",
            "set_comprehension",
        ],
    ),
    (
        "c",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
        ],
    ),
    ("c_sharp", &["block"]),
    (
        "cairo",
        &[
            "block",
            "function_definition",
            "loop_expression",
            "if_expression",
            "match_expression",
            "match_arm",
            "struct_item",
            "enum_item",
            "impl_item",
        ],
    ),
    (
        "capnp",
        &[
            "message",
            "annotation_targets",
            "const_list",
            "enum",
            "interface",
            "implicit_generics",
            "generics",
            "group",
            "method_parameters",
            "named_return_types",
            "struct",
            "struct_shorthand",
            "union",
        ],
    ),
    (
        "commonlisp",
        &["defun", "sym_lit", "loop_macro", "list_lit"],
    ),
    ("corn", &["object", "array"]),
    ("cpon", &["meta_map", "map", "array"]),
    (
        "cpp",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
            "class_specifier",
            "template_declaration",
            "body",
            "template_function",
            "template_method",
            "function_declarator",
            "lambda_expression",
            "catch_clause",
            "requires_expression",
        ],
    ),
    (
        "cuda",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
            "class_specifier",
            "template_declaration",
            "body",
            "template_function",
            "template_method",
            "function_declarator",
            "lambda_expression",
            "catch_clause",
            "requires_expression",
        ],
    ),
    ("cue", &["field", "for_clause"]),
    (
        "dart",
        &[
            "body",
            "block",
            "if_statement",
            "for_statement",
            "while_statement",
            "try_statement",
            "catch_clause",
            "finally_clause",
        ],
    ),
    ("devicetree", &["node", "integer_cells"]),
    (
        "ecma",
        &[
            "statement_block",
            "function",
            "arrow_function",
            "function_declaration",
            "method_definition",
            "for_statement",
            "for_in_statement",
            "catch_clause",
        ],
    ),
    ("elixir", &["call", "stab_clause"]),
    ("elsa", &["reduction"]),
    (
        "fennel",
        &[
            "let_form",
            "fn_form",
            "lambda_form",
            "each_form",
            "for_form",
            "collect_form",
            "icollect_form",
            "accumulate_form",
            "fcollect_form",
            "faccumulate_form",
            "case_form",
            "match_form",
            "case_try_form",
            "match_try_form",
            "if_form",
        ],
    ),
    ("firrtl", &["circuit", "module", "else", "when"]),
    (
        "fish",
        &[
            "command",
            "function_definition",
            "if_statement",
            "for_statement",
            "begin_statement",
            "while_statement",
            "switch_statement",
        ],
    ),
    ("forth", &["word_definition"]),
    ("fusion", &["block", "eel_arrow_function", "eel_object"]),
    (
        "gdscript",
        &[
            "if_statement",
            "elif_clause",
            "else_clause",
            "for_statement",
            "while_statement",
            "function_definition",
            "constructor_definition",
            "class_definition",
            "match_statement",
            "pattern_section",
            "lambda",
            "get_body",
            "set_body",
        ],
    ),
    ("git_config", &["section"]),
    ("gleam", &["function_body", "case_clause"]),
    ("glimmer", &["element_node", "block_statement"]),
    (
        "glsl",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
        ],
    ),
    (
        "go",
        &[
            "func_literal",
            "function_declaration",
            "if_statement",
            "block",
            "expression_switch_statement",
            "for_statement",
            "method_declaration",
        ],
    ),
    ("godot_resource", &["section"]),
    (
        "hare",
        &[
            "module",
            "function_declaration",
            "if_statement",
            "for_statement",
            "match_expression",
            "switch_expression",
        ],
    ),
    ("heex", &["component", "slot", "tag"]),
    ("hjson", &["object", "array"]),
    (
        "hlsl",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
            "class_specifier",
            "template_declaration",
            "body",
            "template_function",
            "template_method",
            "function_declarator",
            "lambda_expression",
            "catch_clause",
            "requires_expression",
        ],
    ),
    ("html", &["element"]),
    (
        "ispc",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
            "template_declaration",
            "foreach_statement",
            "foreach_instance_statement",
            "unmasked_statement",
        ],
    ),
    (
        "java",
        &[
            "body",
            "lambda_expression",
            "enhanced_for_statement",
            "block",
            "if_statement",
            "consequence",
            "alternative",
            "try_statement",
            "catch_clause",
            "for_statement",
            "constructor_declaration",
            "method_declaration",
        ],
    ),
    (
        "javascript",
        &[
            "statement_block",
            "function",
            "arrow_function",
            "function_declaration",
            "method_definition",
            "for_statement",
            "for_in_statement",
            "catch_clause",
            "jsx_element",
        ],
    ),
    ("json", &["object", "array"]),
    ("jsonc", &["object", "array"]),
    (
        "jsonnet",
        &[
            "parenthesis",
            "anonymous_function",
            "object",
            "field",
            "local_bind",
        ],
    ),
    (
        "julia",
        &[
            "function_definition",
            "short_function_definition",
            "macro_definition",
            "for_statement",
            "while_statement",
            "try_statement",
            "catch_clause",
            "finally_clause",
            "let_statement",
            "quote_statement",
            "do_clause",
        ],
    ),
    (
        "kconfig",
        &[
            "config",
            "menuconfig",
            "choice",
            "comment_entry",
            "menu",
            "if",
        ],
    ),
    ("kdl", &["node", "node_children"]),
    (
        "kotlin",
        &[
            "if_expression",
            "when_expression",
            "when_entry",
            "for_statement",
            "while_statement",
            "do_while_statement",
            "lambda_literal",
            "function_declaration",
            "primary_constructor",
            "secondary_constructor",
            "anonymous_initializer",
            "class_declaration",
            "enum_class_body",
            "enum_entry",
            "interpolated_expression",
        ],
    ),
    (
        "lua",
        &[
            "do_statement",
            "while_statement",
            "repeat_statement",
            "if_statement",
            "for_statement",
            "function_declaration",
            "function_definition",
        ],
    ),
    (
        "luau",
        &[
            "do_statement",
            "while_statement",
            "repeat_statement",
            "if_statement",
            "for_statement",
            "function_declaration",
            "function_definition",
        ],
    ),
    ("matlab", &["function_definition"]),
    ("mlir", &["region"]),
    (
        "nim",
        &[
            "if",
            "case",
            "try",
            "for",
            "while",
            "block",
            "static_statement",
            "proc_declaration",
            "func_declaration",
            "method_declaration",
            "iterator_declaration",
            "converter_declaration",
            "template_declaration",
            "macro_declaration",
            "proc_expression",
            "func_expression",
            "iterator_expression",
            "concept_declaration",
        ],
    ),
    (
        "nix",
        &[
            "let_expression",
            "rec_attrset_expression",
            "function_expression",
        ],
    ),
    (
        "nqc",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
        ],
    ),
    (
        "objc",
        &[
            "preproc_function_def",
            "for_statement",
            "if_statement",
            "while_statement",
            "function_definition",
            "compound_statement",
            "struct_specifier",
        ],
    ),
    (
        "ocaml",
        &[
            "compilation_unit",
            "structure",
            "signature",
            "module_binding",
            "functor",
            "let_binding",
            "match_case",
            "class_binding",
            "class_function",
            "method_definition",
            "let_expression",
            "fun_expression",
            "for_expression",
            "let_class_expression",
            "object_expression",
            "attribute_payload",
        ],
    ),
    (
        "ocaml_interface",
        &[
            "compilation_unit",
            "structure",
            "signature",
            "module_binding",
            "functor",
            "let_binding",
            "match_case",
            "class_binding",
            "class_function",
            "method_definition",
            "let_expression",
            "fun_expression",
            "for_expression",
            "let_class_expression",
            "object_expression",
            "attribute_payload",
        ],
    ),
    ("odin", &["block", "declaration", "statement"]),
    (
        "pascal",
        &[
            "root",
            "defProc",
            "lambda",
            "declProc",
            "declProcRef",
            "exceptionHandler",
        ],
    ),
    ("perl", &["block", "block_statement"]),
    (
        "php",
        &[
            "class_declaration",
            "method_declaration",
            "function_definition",
            "anonymous_function",
        ],
    ),
    (
        "pony",
        &[
            "use_statement",
            "actor_definition",
            "class_definition",
            "primitive_definition",
            "interface_definition",
            "trait_definition",
            "struct_definition",
            "constructor",
            "method",
            "behavior",
            "if_statement",
            "iftype_statement",
            "elseif_block",
            "elseiftype_block",
            "else_block",
            "for_statement",
            "while_statement",
            "try_statement",
            "with_statement",
            "repeat_statement",
            "recover_statement",
            "match_statement",
            "case_statement",
            "parenthesized_expression",
            "tuple_expression",
            "array_literal",
            "object_literal",
        ],
    ),
    (
        "puppet",
        &[
            "block",
            "defined_resource_type",
            "parameter_list",
            "attribute_type_entry",
            "class_definition",
            "node_definition",
            "resource_declaration",
            "selector",
            "method_call",
            "case_statement",
            "hash",
            "array",
        ],
    ),
    (
        "python",
        &[
            "module",
            "class_definition",
            "function_definition",
            "dictionary_comprehension",
            "list_comprehension",
            "set_comprehension",
        ],
    ),
    (
        "ql",
        &[
            "module",
            "dataclass",
            "datatype",
            "select",
            "body",
            "conjunction",
        ],
    ),
    ("query", &["named_node", "anonymous_node", "grouping"]),
    ("r", &["function_definition"]),
    ("rasi", &["rule_set"]),
    ("re2c", &["body"]),
    (
        "risor",
        &[
            "function_declaration",
            "if_statement",
            "block",
            "switch_statement",
            "for_statement",
        ],
    ),
    ("ron", &["array", "map", "struct", "tuple"]),
    ("rst", &["directive"]),
    ("ruby", &["method", "class", "block", "do_block"]),
    (
        "rust",
        &[
            "block",
            "function_item",
            "closure_expression",
            "while_expression",
            "for_expression",
            "loop_expression",
            "if_expression",
            "match_expression",
            "match_arm",
            "expression_statement",
            "struct_item",
            "enum_item",
            "impl_item",
        ],
    ),
    (
        "scala",
        &[
            "template_body",
            "lambda_expression",
            "function_definition",
            "block",
        ],
    ),
    (
        "smali",
        &[
            "class_directive",
            "expression",
            "annotation_directive",
            "array_data_directive",
            "method_definition",
            "packed_switch_directive",
            "sparse_switch_directive",
            "subannotation_directive",
        ],
    ),
    ("sparql", &["triples_block"]),
    (
        "squirrel",
        &[
            "script",
            "class_declaration",
            "enum_declaration",
            "function_declaration",
            "attribute_declaration",
            "array",
            "block",
            "table",
            "anonymous_function",
            "parenthesized_expression",
            "if_statement",
            "else_statement",
            "while_statement",
            "do_while_statement",
            "switch_statement",
            "for_statement",
            "foreach_statement",
            "try_statement",
            "catch_statement",
        ],
    ),
    (
        "starlark",
        &[
            "function_definition",
            "dictionary_comprehension",
            "list_comprehension",
            "set_comprehension",
        ],
    ),
    (
        "supercollider",
        &[
            "function_call",
            "code_block",
            "function_block",
            "control_structure",
        ],
    ),
    ("svelte", &["element"]),
    (
        "swift",
        &[
            "statements",
            "for_statement",
            "while_statement",
            "repeat_while_statement",
            "do_statement",
            "if_statement",
            "guard_statement",
            "switch_statement",
            "property_declaration",
            "function_declaration",
            "class_declaration",
            "protocol_declaration",
        ],
    ),
    (
        "systemtap",
        &[
            "function_definition",
            "statement_block",
            "if_statement",
            "while_statement",
            "for_statement",
            "foreach_statement",
            "catch_clause",
        ],
    ),
    ("t32", &["block"]),
    (
        "tablegen",
        &[
            "class",
            "multiclass",
            "def",
            "defm",
            "defset",
            "defvar",
            "foreach",
            "if",
            "let",
        ],
    ),
    (
        "teal",
        &[
            "anon_function",
            "function_statement",
            "if_statement",
            "for_body",
            "repeat_statement",
            "while_body",
            "do_statement",
        ],
    ),
    ("thrift", &["definition"]),
    (
        "tiger",
        &["for_expression", "let_expression", "function_declaration"],
    ),
    (
        "tlaplus",
        &[
            "bounded_quantification",
            "choose",
            "function_definition",
            "function_literal",
            "lambda",
            "let_in",
            "module",
            "module_definition",
            "operator_definition",
            "set_filter",
            "set_map",
            "unbounded_quantification",
            "non_terminal_proof",
            "suffices_proof_step",
            "theorem",
            "pcal_algorithm",
            "pcal_macro",
            "pcal_procedure",
            "pcal_with",
        ],
    ),
    ("toml", &["table", "table_array_element"]),
    (
        "tsx",
        &[
            "statement_block",
            "function",
            "arrow_function",
            "function_declaration",
            "method_definition",
            "for_statement",
            "for_in_statement",
            "catch_clause",
            "jsx_element",
        ],
    ),
    ("turlte", &["turtle_doc"]),
    (
        "typescript",
        &[
            "statement_block",
            "function",
            "arrow_function",
            "function_declaration",
            "method_definition",
            "for_statement",
            "for_in_statement",
            "catch_clause",
        ],
    ),
    ("ungrammar", &["grammar"]),
    ("usd", &["block", "metadata"]),
    ("uxntal", &["macro", "memory_execution", "subroutine"]),
    (
        "v",
        &[
            "function_declaration",
            "if_expression",
            "block",
            "for_statement",
        ],
    ),
    (
        "verilog",
        &[
            "loop_generate_construct",
            "loop_statement",
            "conditional_statement",
            "case_item",
            "function_declaration",
            "always_construct",
            "module_declaration",
        ],
    ),
    ("vim", &["function_definition"]),
    ("vue", &["element", "template_element"]),
    ("wing", &["block"]),
    ("yaml", &["block_node"]),
    (
        "yuck",
        &[
            "ast_block",
            "list",
            "array",
            "expr",
            "json_array",
            "json_object",
            "parenthesized_expression",
        ],
    ),
];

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
        compute(&lines, 0, OPTS, chars, None)
            .iter()
            .map(|r| r.cells.iter().map(|c| c.ch).collect())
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
