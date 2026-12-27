# 0062. An installed grammar keeps no source

Accepted, 2026-12-27

**Decision:**
- A grammar from the catalog is compiled at install time and its `src/` is removed. The parser is then opened from `lib/`.
- A package that still has `src/parser.c` is compiled as before, so grammars added by hand keep working.

**Why:** the generated `parser.c` made 12 grammars take 35 MB. Without it they take 5 MB.

**Cost:** a compiled parser can't be rebuilt in place. One that stops opening (copied to another architecture, say) is reinstalled with `ruvi --install-grammar`. The loader only builds without its default features when `tree-sitter-highlight` and `tree-sitter-tags` are on, so both are in the dependency graph.

**Rejected:**
- Leave an empty `parser.c` behind: it relies on the loader comparing file times.
- Open the library with `libloading` in Ruvi: needs `unsafe`.
