# 0025. Plugin sidecars: Ruvi installs the helpers a plugin's config lists

Accepted, 2026-12-16

**Decision:**
- A plugin names the config key that holds its helpers (`[sidecars] config = "agents"`). Every table there with a `url` is a sidecar. It needs a `version`; Ruvi reads only those two keys. Project overrides never add one.
- The sidecar's repository has a `ruvi-sidecar.toml` with `executable` and `[release] assets`.
- Ruvi installs it right after the plugin, with the same checksum, lock and rollback rules, in `<data>/plugin-sidecars/<plugin>/<name>/`.
- Ruvi never runs a sidecar. The plugin reads `installed.toml` and runs it.

**Why:** one package manager does every download, only listed agents are installed, and the core learns nothing about agents. The plugin's data directory stays non-executable.

**Rejected:**
- Bundling drivers with the harness: everyone downloads all of them.
- A default Claude agent: plugin config is always explicit.
- `[plugin.<name>.sidecars.<id>]`: the agent and its driver would be written in two places.
- The daemon downloading drivers: a second downloader, with network access.
- A `rev` pin: there is no executable to run.
