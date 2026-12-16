# 0025. Plugin sidecars: Ruvi installs the helper executables a plugin's config lists

- Status: accepted
- Decided by: Rue, 2026-12-16

## Context
`ruvi-harness` starts agents through drivers (decision 0012), such as
`ruvi-harness-claude-driver`. Until now the user downloaded the driver by
hand, checked it against `SHA256SUMS`, put it on `$PATH` and wrote its path
in the backend's `command`, while Ruvi already does all of that for plugins
(decision 0014). Rue wants a user of the Claude backend to install only
Claude Code; the rest comes from `config.toml`. Backends stay explicit in the
config, so a user of another backend never downloads a driver they do not
use.

## Decision
- A plugin may declare **sidecars** in its `ruvi-plugin.toml`:
  `[sidecars] config = "agents"`. Every table under that key of the
  plugin's own config whose entry has a `url` is a sidecar, keyed by the
  table's name:

  ```toml
  [plugin.ruvi-harness.config.agents.claude]
  kind = "driver"
  url = "https://github.com/Rue0612/ruvi-harness-claude-driver"
  version = "0.1"
  ```

  Ruvi reads only `url` and `version` there; the rest of the table is the
  plugin's. `version` is required: a sidecar always comes from a release.
  Per-project overrides (`[[plugin.<name>.projects]]`) never add sidecars.
- A sidecar repository has a `ruvi-sidecar.toml` at its root with
  `[sidecar] executable` (the file name to install it as) and
  `[release] assets` (same shape as a plugin's). Ruvi ignores any other
  table, so the plugin can keep its own settings for the sidecar there.
- `ruvi --sync`, `:Packages` and `--update-plugin` handle sidecars right after
  their plugin, the same way as a plugin's executable (decision 0014): fetch
  the source at the release commit, download the asset for this platform,
  check its SHA-256 against `packages.lock` or the release's `SHA256SUMS`,
  and record it in `packages.lock` as a `[[sidecar]]` entry. Nothing is built.
- A sidecar is installed at
  `<data>/plugin-sidecars/<plugin>/<name>/bin/<executable>`, next to its
  source and `installed.toml`, with the same atomic store and `.prev`
  rollback as every package. This path is the contract with the plugin: the
  plugin (or its daemon) reads `installed.toml` and runs the executable
  itself. Ruvi never runs a sidecar.
- Reports name a sidecar `<plugin>/<name>`. Sync installs it right after
  its plugin, and `--update-plugin <name>` moves it to its newest matching
  release with the plugin. A sidecar no config lists is left on disk like
  any unlisted package, and its lock pin goes when its plugin's does.

## Rationale
- One package manager does every download, with the same checksum and lock
  rules, so a driver is as reproducible across machines as a plugin.
- Only agents the user listed are downloaded: nothing is bundled.
- Ruvi learns no harness concept. The plugin's manifest says which part of its
  config holds sidecars, so core stays generic and decision 0012 holds: a
  sidecar is not a plugin, has no `[plugin.<name>]` table, no capabilities and
  no dependency graph.
- The plugin's data directory stays non-executable (W^X, decision 0012):
  sidecars live in Ruvi's package store, written only by the package manager.

## Alternatives rejected
- Bundling the drivers in the harness release (Rue): every user downloads
  every driver.
- An implicit default Claude backend (Rue): plugin config is always explicit.
- A host-level `[plugin.<name>.sidecars.<id>]` table: the backend and its
  driver would be written in two places that must agree.
- Letting the harness daemon download drivers itself: a second downloader
  with its own checksum and lock rules, and network access for the daemon.
- A `rev` pin for sidecars: it has no release executable, so there would be
  nothing to run; a hand-built driver uses the backend's `command` instead.
