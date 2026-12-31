# 0051. The terminal never splits the screen

Accepted, 2026-12-26

**Decision:**
- The terminal frontend has no splits, not even as an option. `:split`, `:vsplit`, `<C-w>s` and `<C-w>v` go to a file's tab, or say that the file is already open.
- `:diffsplit` and the review of an agent's change still show two files side by side: that is what they are for.
- `[windows]` no longer takes `"split"`, except in `diff`. `config_version` 4 removes it from older files (0026).
- The layout code stays in `ruvi-core`. Splits as an option belong to the graphical frontend (`T7.5`).

This changes 0004 and 0048, where `[windows]` could still ask for splits.

**Why:** tabs show every open file in the terminal. A second way of arranging them is more to learn and to keep working.

**Rejected:**
- Splits off by default, on with `[windows]` (0004): the option is not wanted in the terminal.
- Removing the layout code: the graphical frontend and `:diffsplit` need it.

**Fixed panels are not splits** (2026-12-29): the file tree's sidebar and the debugger's panel keep columns at the left (`ruvi_core::side_panel`), and the quickfix and location lists keep a strip under the code. Ruvi places them; the user does not arrange them.
