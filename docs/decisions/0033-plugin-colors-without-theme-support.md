# 0033. Plugin colors work in themes that don't know the plugin

- Status: accepted
- Decided: 2026-12-23

## Context
A theme starts from its parent or from built-in Catppuccin Mocha, and keys it
leaves out keep that value. A light theme that sets only general colors keeps
Mocha's dark plugin colors. Every plugin must look right in a theme that
doesn't know it and in one that does.

## Decision
1. Plugin keys (`plugin_*`, and core keys used only by plugin UI such as
   `transcript_*`) are derived unless a theme in the `inherits` chain sets
   them. A theme that styles plugins sets all seven style roles (`accent`,
   `key`, `muted`, `ok`, `warn`, `error`, `info`); derivation runs only when
   it sets none. Only some: ruvi ignores them, shows a warning naming the
   theme, the set and the missing keys, and derives all seven. The brand
   (logo) roles are optional. Built-in Mocha sets only the brand roles.
   General keys a theme leaves out are not derived: they keep the parent's
   or Mocha's value.
2. Derivation reads only general keys every theme sets: syntax `keyword`,
   `number`, `string` and `function`, `sign_fg` and `diagnostic_*_fg`, which
   give Mocha's current plugin colors exactly. Mixes (chat backgrounds) use
   named constants listed in `:help theme`. The brand roles stay ruvi's
   colors in every theme that doesn't set them, since they draw the logo.
3. A theme can style one plugin in `[plugin.<name>]`, with the same role
   names and the same all-or-none rule. A complete table wins for that
   plugin over the shared roles, which win over the derived value.

## Rationale
Derived values follow any theme; the per-plugin table is what lets a theme
that knows a plugin style it alone.

## Alternatives rejected
- Fall back to Mocha's fixed values: breaks light themes.
- Fill an incomplete set key by key: a theme that claims a plugin must give
  all its colors.
- Refuse the whole theme over an incomplete set: one missing key turns the
  screen into Mocha.
- Brand roles required: without them the logo keeps ruvi's own colors.
- Derive general keys a theme leaves out: a complete theme defines them.
- Shared roles only: a theme can't style one plugin without the others.
- Plugins ship their own colors: they ignore the user's theme.
