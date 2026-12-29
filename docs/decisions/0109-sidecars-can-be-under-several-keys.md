# 0109. A plugin's sidecars can be under several config keys

Accepted, 2026-12-29. Extends 0025.

**Decision:** `[sidecars] config` takes one key, or a list of them (`["agents", "tools"]`). All else in 0025 stays. A sidecar's name counts once in all the keys of a plugin: the same name under a later key is an error, and isn't installed.

**Why:** the harness will have tools, such as a terminal, beside its agents. Both are helpers that Ruvi downloads and never runs, so they need the same checks, lock and rollback. In a table of their own, a tool can't pass for an agent.

**Limits:**
- A Ruvi from before this refuses a manifest with a list. A plugin with one needs the newer Ruvi.
- The `sites` of a tool count for the plugin's service, as those of an agent do. Keeping them apart is the service's work.

**Rejected:**
- Tools in `agents`, with a `kind`: every list of agents would have to leave them out.
- Folders with the key in their path: every installed sidecar would move, only to allow two with one name.
- Several `[sidecars]` tables: more to write, with nothing else to say in them.
