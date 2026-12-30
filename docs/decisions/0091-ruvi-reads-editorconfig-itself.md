# 0091. Ruvi reads `.editorconfig` itself

Accepted, 2026-12-29.

**Decision:** `ec4rs` is removed. `ruvi-core/src/editorconfig.rs` reads the comments, sections and `key = value` lines, and keeps only the settings Ruvi knows. The patterns were already Ruvi's (0075). A file means what it meant with `ec4rs` 1.2.

**Why:** only its reading of lines was still used, which is small. It is one package less that reads a project's file.

**Rejected:**
- Keep `ec4rs`: a dependency for a key and a value on each line.
