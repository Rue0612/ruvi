# 0062. An installed grammar keeps no source

Accepted, 2026-12-27

**Decision:**
- A grammar from the catalog is compiled at install time and its `src/` is removed. The parser is then opened from `lib/`.
- A package that still has `src/parser.c` is compiled as before, so grammars added by hand keep working.
- Later (`T7.7`), grammars come already compiled: Ruvi builds, signs and hosts them for the 5 release platforms, and the package manager downloads them, the most used languages first. Compiling locally stays as the fallback.

**Why:** the generated `parser.c` made 12 grammars take 35 MB. Without it they take 5 MB.

**Why compiled grammars later:** installing gets faster and needs no C compiler. They are opened without their source, which this decision already does. The cost is that building, signing and hosting every grammar for every platform becomes ours, so it waits until Ruvi is ready to use.

**Cost:** a compiled parser can't be rebuilt in place. One that stops opening (copied to another architecture, say) is reinstalled with `ruvi --install-grammar`. The loader only builds without its default features when `tree-sitter-highlight` and `tree-sitter-tags` are on, so both are in the dependency graph.

**Rejected:**
- A lexer and parser written by us for each language, as JetBrains does: Tree-sitter already has them for hundreds of languages.
- Highlighting through the plugin API: Ruvi's plugins run in another process, for safety, so colors sent that way would slow typing down.
- Leave an empty `parser.c` behind: it relies on the loader comparing file times.
- Open the library with `libloading` in Ruvi: needs `unsafe`.
