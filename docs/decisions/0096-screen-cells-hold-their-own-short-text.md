# 0096. Screen cells hold their own short text

Accepted, 2026-12-29.

**Decision:** `compact_str` is removed. `InlineText` (`ruvi-tui/src/ui/inline_text.rs`) keeps up to 22 bytes of text inside a screen cell, without `unsafe`. Longer text goes to the grid's table, as before. Everywhere else (file types, key descriptions, names) a plain `String` does.

**Why:** only the screen's cells need short text without allocating. `compact_str` has about 180 uses of `unsafe` for that, and brought in two more packages. A cell stays at 40 bytes and memory is the same. Drawing a 200x50 screen costs about 0.1 ms more.

**Limits:** the library kept 24 bytes in the cell. The rare characters of 23 or 24 bytes now go to the table, which draws them the same.

**Rejected:**
- Keep `compact_str`: a lot of `unsafe` for a small gain.
- `String` in the cells: one allocation for each cell drawn.
- 24 bytes in the cell: every cell would grow to 44 bytes for almost no text.
