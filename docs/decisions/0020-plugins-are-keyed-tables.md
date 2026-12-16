# 0020. Plugins are `[plugins.<name>]` tables, not `[[plugin]]`

- Status: superseded by 0023 (the header became singular, `[plugin.<name>]`, and `[[plugin]]` is no longer read)
- Decided by: Rue, 2026-12-16

## Context
Plugins were an array of tables, `[[plugin]]` with a `name` key. A plugin's own
options (`[plugin.config.*]`, `[[plugin.projects]]`) belong to the *last*
`[[plugin]]` entry, so their meaning depended on the order of the file. A
`[plugin.config.backends.claude]` written without a `[[plugin]]` before it made
TOML reject the whole `config.toml`, and Ruvi silently started with defaults
(only `ruvi.log` said why).

## Decision
- Each plugin is a keyed table whose header is its name:
  `[plugins.ruvi-harness]` with `url`, `version`, `allow`, ... and its own
  options in `[plugins.ruvi-harness.config.*]`, per-project overrides in
  `[[plugins.ruvi-harness.projects]]`. Order in the file no longer matters, and
  a plugin cannot be listed twice (TOML forbids a repeated header).
- The name is the header. A `name = "..."` inside the table that differs from
  it is a config problem and the plugin is not installed.
- `[plugins]` already held the host settings (`max_restarts`, timeouts, ...).
  Both live in the same table: scalar keys are settings, sub-tables are
  plugins. A plugin cannot be named like a setting.
- The old `[[plugin]]` form is still read (dotfiles keep working), and Ruvi
  shows a warning at startup that names the new header. It will be removed in
  a later release; `[[plugin]]` and `[plugins.<name>]` for the same name is a
  config problem ("listed twice").
- Everything keyed by plugin name (`packages.lock`, the data directory,
  `--install-plugin <name>`) is unchanged: only the config syntax moved.

## Rejected alternatives
- Keep `[[plugin]]` and add a `plugin = "name"` key to each sub-table: still
  order-dependent for `[plugin.config.*]`.
- Drop the old form at once: breaks existing configs for no gain.
- Move the host settings to another table (`[plugin_host]`) to avoid sharing
  `[plugins]`: one more breaking rename; not needed since scalars and tables
  cannot be confused.
