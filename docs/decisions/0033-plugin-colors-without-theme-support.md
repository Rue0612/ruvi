# 0033. Plugin colors work in themes that don't know the plugin

Accepted, 2026-12-23. Not built yet.

**Decision:**
- Plugin keys (`plugin_*`, and core keys only plugins use, like `transcript_*`) are derived, unless a theme in the `inherits` chain sets them. Built-in Mocha sets none, and its formulas give today's look.
- They derive only from general keys: `fg`, `bg`, `cursorline_bg`, `float_title_fg`, `gutter_fg` and `diagnostic_*_fg`. The mix amounts are named constants, listed in `:help theme`.
- A theme can style one plugin in `[plugin.<name>]`, with the same names. That table wins, then the shared key, then the derived color.

**Why:** a key that a theme leaves out keeps Mocha's color, so a light theme gets dark plugin colors. Derived colors follow any theme.

**Rejected:**
- Mocha's fixed colors as the fallback: breaks light themes.
- Shared keys only: a theme can't style one plugin alone.
- Colors from the plugin: they ignore the user's theme.
