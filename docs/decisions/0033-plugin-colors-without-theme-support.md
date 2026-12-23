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
   them. Built-in Mocha sets none; its formulas give today's look.
2. Derivation reads only general keys (`fg`, `bg`, `cursorline_bg`,
   `float_title_fg`, `gutter_fg`, `diagnostic_*_fg`); mix amounts are named
   constants listed in `:help theme`.
3. A theme can style one plugin in `[plugin.<name>]`, with the same role
   names. Order: that table, then the shared role, then the derived value.

## Rationale
Derived values follow any theme; the per-plugin table is what lets a theme
that knows a plugin style it alone.

## Alternatives rejected
- Fall back to Mocha's fixed values: breaks light themes.
- Shared roles only: a theme can't style one plugin without the others.
- Plugins ship their own colors: they ignore the user's theme.
