# 0033. Plugin colors work in themes that don't know the plugin

Accepted, 2026-12-23. The `transcript_*` keys aren't built yet.

**Decision:**
- Plugin keys (`plugin_*`, and core keys only plugins use, like `transcript_*`) are derived, unless a theme in the `inherits` chain sets them.
- A theme that styles plugins sets all seven styles (`accent`, `key`, `muted`, `ok`, `warn`, `error`, `info`). With only some, Ruvi ignores them, warns which ones are missing, and derives all seven.
- The brand colors are optional, and keep ruvi's colors because they draw the logo. Built-in Mocha sets only them.
- Colors derive only from general keys: syntax `keyword`, `number`, `string` and `function`, `sign_fg` and `diagnostic_*_fg`. In Mocha they give the same colors as before. Mix amounts are named constants, listed in `:help theme`.
- A theme can style one plugin in `[plugin.<name>]`, with the same names and rules. That table wins, then the shared keys, then the derived colors.
- A general key that a theme leaves out isn't derived. It keeps the parent's or Mocha's color.

**Why:** a key that a theme leaves out keeps Mocha's color, so a light theme got dark plugin colors. Derived colors follow any theme.

**Rejected:**
- Mocha's fixed colors as the fallback: breaks light themes.
- Fill in only the missing keys: a theme that claims a plugin must give all its colors.
- Refuse the whole theme: one missing key would turn the screen into Mocha.
- Required brand colors: without them the logo keeps ruvi's own.
- Derive general keys: a complete theme sets them.
- Shared keys only: a theme can't style one plugin alone.
- Colors from the plugin: they ignore the user's theme.
