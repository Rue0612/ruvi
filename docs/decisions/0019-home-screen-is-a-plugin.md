# 0019. The home screen is a plugin, listed in a shipped config.toml

- Status: accepted
- Decided by: Rue, 2026-12-15

## Context
Ruvi got a brand (logo, colors, a terminal splash). The splash is the natural
home screen when Ruvi starts without a file. Rue wants users to choose among
homes, so the home cannot live in the core: other plugins (for example
`ruvi-harness`, opening a project straight on an agent screen) must be able
to be the home too. The plugin API could not draw one: views are floats or
panels with a border and legend, they take the keyboard, and a span has one
color, while a logo in half-blocks needs two colors per cell. Startup has two
hard rules: Frame 1 within the cold-start budget, and 0% CPU when idle.

## Decision
- `home` in `config.toml` names the plugin that draws the home screen. The
  default in code is `""` (none).
- Ruvi draws Frame 1 (the empty editor) without waiting for any plugin. Then,
  when it started without a file, a directory or text on stdin, it starts that
  plugin and sends it `home/show`.
- The plugin opens one view of the new kind `home` (`ui/open`, view id 0)
  and animates it with `ui/update`. Ruvi fills the editor area with the
  theme's background and centers the lines; no border, legend or keys, and
  it never takes the keyboard. Floats and panels draw over it.
- The home goes away for good when a file is opened, the text changes or
  Insert mode starts; the plugin then gets `ui/closed`. Only the plugin
  `home` names may open a home, and only before it went away.
- Spans get an optional `bg` style, and two styles `brand` and `brand-dark`
  map to the new theme keys `plugin_brand_fg` and `plugin_brand_dark_fg`. So
  plugins still never pick a color.
- Plugins are always listed explicitly in `config.toml`. Ruvi ships a
  pre-made `config.toml` (`crates/ruvi/assets/default-config.toml`) with
  `home = "ruvi-home"` and its `[[plugin]]` entry (`allow = ["ui"]`). When
  `config.toml` does not exist, Ruvi uses that text and writes it to disk
  after Frame 1, off the main thread. An existing `config.toml` is never
  changed.
- The animation in `ruvi-home` blinks the cursor a few times and then stays
  still, so the plugin stops sending updates and idle CPU stays at 0%.
  Timings live in the plugin's own config.

## Rationale
- A plugin keeps the core small and makes the home replaceable without new
  core code for each home.
- Frame 1 never depends on a process starting, so the cold-start gate is
  unchanged.
- A shipped config makes the default visible: the user sees in their own
  file which plugin draws the home and can remove it, which is the rule for
  every plugin.
- `bg` and brand styles keep the "theme decides every color" rule while
  allowing half-block art.

## Alternatives rejected
- Implicit install of `ruvi-home` with no `config.toml` entry: rejected by
  Rue; plugin config is always explicit.
- Draw the splash in the core: not replaceable, and Rue wants the home to be
  a choice.
- Merge the home lines into existing `config.toml` files: Ruvi never edits a
  user's file; the lines are documented to copy instead.
- A `ruvi --init` command to write the config: one more step a new user has
  to know; writing on the first start needs none.
- A float or panel view for the home: they have borders and take the
  keyboard, so the user could not just start typing.
- A cursor that blinks forever: keeps the plugin and Ruvi waking up, against
  the 0% idle CPU rule.

## Known limits
- On the very first start `ruvi-home` is not installed yet, so the home shows
  from the next start.
- The default needs a published `ruvi-home` release (`v0.1.x`).
