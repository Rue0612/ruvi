# 0056. Plugins reach only the sites you list

Accepted, 2026-12-26

**Decision:**
- A plugin reaches no site on the internet unless the user wrote that site in `config.toml`, as `sites = ["api.example.com"]` in its table. Agents use the same key. Ruvi never writes the line itself.
- A plugin's manifest names the sites it needs the same way, under `[permissions]`, with no reason text. A missing one is shown once, with the line to add.
- Ruvi holds the block: a sandboxed plugin has no network of its own, only a filter run by Ruvi that tunnels `CONNECT` to a listed site on port 443. The filter connects only to public addresses and doesn't read the TLS inside.
- The `network` capability goes away. Where Ruvi can't block (no bubblewrap, macOS, Windows), a plugin that asks for sites doesn't start.

**Why:** permission to use the internet belongs to the user, per site, and a list that isn't enforced would only look safe.

**Limits:** only clients that honor `HTTPS_PROXY` work: no plain HTTP, UDP, SSH or raw TCP. A listed site can receive anything the plugin can read. The harness daemon runs outside the plugin sandbox, so it follows the list without Ruvi being able to force it.

**Rejected:**
- A screen that grants the site and a record kept by Ruvi: the list should be where the user can read and edit it.
- A reason per site: not wanted.
- Keeping `network` beside the list.
- A new proxy crate: the filter is small and needs no dependency.

**Status:** the filter exists; nothing uses it yet. `sites`, the sandbox change and the removal of `network` come next.
