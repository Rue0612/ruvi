# 0023. Plugins are `[plugin.<name>]` tables; host settings in `[plugin_host]`

Accepted, 2026-12-16. Supersedes 0020. Old files are migrated by 0026.

**Decision:**
- A plugin is `[plugin.<name>]`. Its options go in `[plugin.<name>.config.*]` and its project overrides in `[[plugin.<name>.projects]]`. Order doesn't matter, and the header is the name.
- How Ruvi runs plugins goes in `[plugin_host]`. An unknown key there is an error.
- `[[plugin]]` and `[plugins]` are no longer read.

**Why:** `[plugin.ruvi-home]` reads as one plugin. There was no release yet, so renaming was cheap.

**Rejected:**
- Plural `[plugins.<name>]`, as in Cargo: reads as several plugins.
- Reading the old forms with a warning: two parsers.
- Host settings in `[plugin]`: they read as a plugin's options, and a plugin couldn't use those names.
- `[plugins]` for the host: one letter away from `[plugin]`.
