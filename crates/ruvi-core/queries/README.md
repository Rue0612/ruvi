# Vendored Tree-sitter queries

Each `<lang>/` directory holds the queries shipped with the official grammar
crate pinned in `Cargo.lock` (all MIT-licensed). They are compiled into
`ruvi-core` with `include_str!`, so no files are read at runtime.

| Directory | Source crate |
| :--- | :--- |
| `bash/` | `tree-sitter-bash` 0.25.1 |
| `c/` | `tree-sitter-c` 0.24.2 |
| `cpp/` | `tree-sitter-cpp` 0.23.4 (C++ also loads `c/highlights.scm` after its own patterns) |
| `diff/` | `tree-sitter-diff` 0.1.0 |
| `html/` | `tree-sitter-html` 0.23.2 |
| `json/` | `tree-sitter-json` 0.24.8 |
| `lua/` | `tree-sitter-lua` 0.5.0 |
| `markdown/`, `markdown_inline/` | `tree-sitter-md` 0.5.4 |
| `rust/` | `tree-sitter-rust` 0.24.2 |
| `toml/` | `tree-sitter-toml-ng` 0.7.0 |

Highlight precedence follows `tree-sitter-highlight`: the innermost node wins,
and for the same node the earliest pattern wins. `folds.scm` and `indents.scm`
are added with fold support.

`luadoc` and `query` are not bundled yet: their only crates.io releases
(`tree-sitter-luadoc` 1.1.0, `tree-sitter-query` 0.1.0) link the old
`tree-sitter` 0.20 runtime, which is incompatible with 0.25.
