# 0097. Tree-sitter 0.27 and Rust 1.90

Accepted, 2026-12-29.

**Decision:** Ruvi uses tree-sitter 0.27, which needs Rust 1.90, so that is now the oldest Rust that builds Ruvi. notify stays on version 8.

**Why:** 0.27 is the maintained release. The lock file loses 15 packages, mostly old copies of ones Ruvi has anyway, and gains none.

**What stays the same:**
- Compiled parsers. Tree-sitter 0.27 reads the same parser versions (13 to 15), and its loader builds every grammar of the catalog to the same bytes. The hashes of decision 0083 stay valid, and nobody installs a grammar again.
- Colors, folds and indent of code without syntax errors.

**Limits:**
- Around a syntax error, tree-sitter 0.27 sometimes recovers in another way. A few words get another color, and a fold can come or go, until the error is fixed. Overall it is neither better nor worse than before.
- If Ruvi is killed while it compiles a package put in the grammars directory by hand, the loader leaves a lock file. Before, it expired after 30 seconds. Now that grammar fails to load, and the error names the file to remove. `--install-grammar` is not affected: each install compiles in a directory of its own.
- The loader still doesn't compile without its highlight and tags features, which Ruvi doesn't use.

**Rejected:**
- Stay on tree-sitter 0.26: no work now, but fixes go to the new version.
- notify 9: Ruvi reports the same changes with both versions, and 9 always brings `xxhash-rust` (BSL-1.0), a license no package of the Linux build has today. Version 8.2.2 is from November 2026 and has no known flaws. Look again if that changes.
