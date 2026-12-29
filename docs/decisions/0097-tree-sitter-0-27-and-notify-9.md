# 0097. Tree-sitter 0.27, notify 9 and Rust 1.91

Accepted, 2026-12-29.

**Decision:** Ruvi uses tree-sitter 0.27 and notify 9. notify 9 needs Rust 1.91, so that is now the oldest Rust that builds Ruvi.

**Why:** both are the maintained releases. The lock file loses 15 packages, mostly old copies of ones Ruvi has anyway, and gains one, `xxhash-rust`.

**What stays the same:**
- Compiled parsers. Tree-sitter 0.27 reads the same parser versions (13 to 15), and its loader builds every grammar of the catalog to the same bytes. The hashes of decision 0083 stay valid, and nobody installs a grammar again.
- Colors, folds and indent of code without syntax errors.
- What Ruvi says about changed files.

**Limits:**
- Around a syntax error, tree-sitter 0.27 sometimes recovers in another way. A few words get another color, and a fold can come or go, until the error is fixed. Overall it is neither better nor worse than before.
- If Ruvi is killed while it compiles a package put in the grammars directory by hand, the loader leaves a lock file. Before, it expired after 30 seconds. Now that grammar fails to load, and the error names the file to remove. `--install-grammar` is not affected: each install compiles in a directory of its own.
- The loader still doesn't compile without its highlight and tags features, which Ruvi doesn't use.
- `xxhash-rust` (BSL-1.0, which `deny.toml` allows) comes with notify and can't be turned off. Only notify's polling watcher calls it, and Ruvi doesn't use that one on Linux.

**Rejected:**
- Stay on tree-sitter 0.26 and notify 8: no work now, but fixes go to the new versions.
