# 0023. Plugins are `[plugin.<name>]` tables; host settings in `[plugin_host]`

- Status: accepted (supersedes 0020)
- Decided by: Rue, 2026-12-16

## Context
Decision 0020 made each plugin a keyed table, `[plugins.ruvi-home]`. Read on
its own, the plural header looks like a block that configures several plugins,
while it configures one. Ruvi has no release and no users besides Rue yet, so
renaming the header now breaks one config; after the first release it would
break everyone's.

## Decision
- Each plugin is a singular keyed table: `[plugin.ruvi-home]` with `url`,
  `version`, `allow`, ...; its own options in `[plugin.<name>.config.*]` and
  per-project overrides in `[[plugin.<name>.projects]]`. The rules of 0020
  stay: the name is the header, order in the file does not matter, a `name`
  inside that differs from the header is a config problem.
- How Ruvi runs plugins (`max_restarts`, the timeouts, `max_message_len`, the
  default window sizes) moves to its own table, `[plugin_host]`. The code
  already calls this part the plugin host (`PluginHost`, `HostOptions`), and
  the name says the keys are about the host, not about one plugin. Unknown
  keys in it are an error, so a typo is not silently ignored.
- The old forms are no longer read, with no deprecation window: only Rue's
  config used them. A `[[plugin]]` array or a `[plugins]` table is reported at
  startup (and by `ruvi --sync` and the other command-line runs) with the
  header to write instead; the plugins in it are not installed until renamed,
  and the rest of `config.toml` still applies.
- Everything keyed by plugin name (`packages.lock`, the data directory,
  `--install-plugin <name>`) is unchanged.

## Rationale
`[plugin.ruvi-home]` reads as "the plugin ruvi-home", like Helix's
`[language-server.rust-analyzer]`. Keeping plugins and host settings in one
table worked only because scalars and sub-tables cannot be confused; with the
singular header, settings under `[plugin]` would read as a plugin's own keys,
so they get a table of their own.

## Alternatives rejected
- Keep the plural `[plugins.<name>]`, as Cargo does with
  `[dependencies.serde]`: common, but the header reads as configuring several
  plugins.
- Keep reading the old forms with a warning: carries two parsers for a config
  nobody else has.
- Keep the host settings in `[plugin]` next to the plugin tables: a plugin
  could not be named like a setting, and `[plugin] max_restarts` reads as a
  plugin's option.
- Name the host table `[plugins]`: one letter from `[plugin]` invites exactly
  the mix-up this decision removes.
