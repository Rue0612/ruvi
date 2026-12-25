# 0024. `home/show` lists the commands the user can type

Accepted, 2026-12-16

**Decision:** `home/show` carries `{ "commands": [{ "name", "desc" }] }`: built-in commands with each alias, then the ones in installed plugins' manifests. The home decides which to show. Commands registered later are not in the list. It also carries `cols` and `rows`, the editor area the home may fill, and is sent again when they change while the home is open.

**Why:** a home can hint at `:Harness` only when it is installed, with no new method and no extra round trip.

**Rejected:**
- A `commands/list` request: one more method for the same data.
- Only plugin names: the home would have to know every command.
- Fixed hints in the plugin: can't hide a command that isn't there.
- Ruvi drawing the hints: the home belongs to its plugin.
- The plugin reading Ruvi's config or lock file: ties it to Ruvi's formats.
