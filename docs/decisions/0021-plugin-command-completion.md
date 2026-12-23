# 0021. Plugin command arguments complete from the manifest and the plugin

Accepted, 2026-12-16

**Decision:**
- Plugin commands show in the `:` popup after the built-in ones.
- `args` lists fixed values for the first argument. They show even before the plugin starts.
- `complete = true` lets Ruvi ask a running plugin with `command/complete`. It asks once per argument, never starts a plugin, never blocks typing, waits 1 second and keeps 1000 values.

**Why:** fixed values cost nothing, and the question covers what only the plugin knows, such as agent ids.

**Rejected:**
- Only fixed values: can't complete live ones.
- Only asking: nothing shows before the plugin starts.
- Asking on every key: Ruvi can filter the answer itself.
- Starting the plugin to ask: completion must never start a process.
