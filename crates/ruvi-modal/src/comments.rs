//! `gc`: comments lines out and back in, by the rules of Neovim's
//! `vim._comment`.

/// The text around a commented line, from Neovim's `commentstring`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommentStyle {
    left: &'static str,
    right: &'static str,
}

const fn line_style(left: &'static str) -> CommentStyle {
    CommentStyle { left, right: "" }
}

/// The comment style of a filetype or a tree-sitter language, or `None` when it has no comments
/// (`json`) or isn't known.
pub(crate) fn comment_style(filetype: &str) -> Option<CommentStyle> {
    Some(match filetype {
        "rust" | "c" | "cpp" | "cs" | "javascript" | "javascriptreact" | "typescript"
        | "typescriptreact" | "go" | "java" | "kt" | "kts" | "swift" | "dart" | "scala"
        | "c_sharp" | "kotlin" | "tsx" | "objc" | "groovy" | "gradle" | "php" | "zig" | "scss"
        | "less" | "proto" | "kdl" | "ron" | "jsonc" | "json5" | "sol" | "glsl" | "wgsl" => {
            line_style("// ")
        }
        "python" | "sh" | "bash" | "ruby" | "perl" | "julia" | "elixir" | "powershell" | "hcl"
        | "terraform" | "starlark" | "zsh" | "fish" | "yaml" | "toml" | "make" | "mk" | "cmake"
        | "dockerfile" | "just" | "gitignore" | "gitattributes" | "editorconfig" | "conf"
        | "cfg" | "rb" | "pl" | "r" | "jl" | "ex" | "exs" | "nix" | "nim" | "tf" | "ps1"
        | "graphql" | "awk" | "service" | "desktop" => line_style("# "),
        "lua" | "sql" | "hs" | "haskell" | "elm" | "adb" | "ads" => line_style("-- "),
        "html" | "xml" | "svg" | "markdown" | "vue" | "svelte" => CommentStyle {
            left: "<!-- ",
            right: " -->",
        },
        "css" => CommentStyle {
            left: "/* ",
            right: " */",
        },
        "ml" | "mli" | "ocaml" => CommentStyle {
            left: "(* ",
            right: " *)",
        },
        "vim" => line_style("\""),
        "tex" | "latex" | "bib" | "erl" | "erlang" => line_style("% "),
        "lisp" | "commonlisp" | "clojure" | "clj" | "elisp" | "el" | "scheme" | "scm" | "asm"
        | "ini" => line_style("; "),
        _ => return None,
    })
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// Splits a line into its indent and the rest.
fn split_indent(line: &str) -> (&str, &str) {
    line.split_at(line.len() - line.trim_start().len())
}

impl CommentStyle {
    fn trimmed(self) -> Self {
        Self {
            left: self.left.trim(),
            right: self.right.trim(),
        }
    }

    pub(crate) fn is_commented(self, line: &str) -> bool {
        let short = self.trimmed();
        line.trim()
            .strip_prefix(short.left)
            .is_some_and(|rest| rest.ends_with(short.right))
    }

    /// Comments `lines` out, or back in when every line with text is a comment.
    pub(crate) fn toggle(self, lines: &[String]) -> Vec<String> {
        let with_text = || lines.iter().map(String::as_str).filter(|l| !is_blank(l));
        if with_text().all(|line| self.is_commented(line)) {
            return lines.iter().map(|line| self.uncomment(line)).collect();
        }
        let indent = with_text()
            .map(|line| split_indent(line).0)
            .min_by_key(|indent| indent.len())
            .unwrap_or_default();
        lines
            .iter()
            .map(|line| self.comment(line, indent))
            .collect()
    }

    fn comment(self, line: &str, indent: &str) -> String {
        if is_blank(line) {
            let short = self.trimmed();
            return format!("{indent}{}{}", short.left, short.right);
        }
        // Another line can be indented with other blanks, so count bytes of its own.
        let text = line.get(indent.len()..).unwrap_or(line);
        format!("{indent}{}{text}{}", self.left, self.right)
    }

    fn uncomment(self, line: &str) -> String {
        let (indent, rest) = split_indent(line);
        let body = rest.trim_end();
        let trail = &rest[body.len()..];
        let inside = |style: Self| {
            // An open comment without text can end in the blank that `body` lost.
            let whole = if style.right.is_empty() { rest } else { body };
            whole.strip_prefix(style.left)?.strip_suffix(style.right)
        };
        let Some(text) = inside(self).or_else(|| inside(self.trimmed())) else {
            return line.to_owned();
        };
        if is_blank(text) {
            return text.to_owned();
        }
        let trail = if self.right.is_empty() { "" } else { trail };
        format!("{indent}{text}{trail}")
    }
}

/// The rows of the comment block around `row`, for the `gc` text object.
pub(crate) fn comment_block(
    style: CommentStyle,
    row: usize,
    rows: usize,
    line: impl Fn(usize) -> String,
) -> Option<(usize, usize)> {
    let commented = |r: usize| style.is_commented(&line(r));
    if !commented(row) {
        return None;
    }
    let first = (0..row).rev().take_while(|&r| commented(r)).last();
    let last = (row + 1..rows).take_while(|&r| commented(r)).last();
    Some((first.unwrap_or(row), last.unwrap_or(row)))
}

#[cfg(test)]
#[path = "comments_tests.rs"]
mod tests;
