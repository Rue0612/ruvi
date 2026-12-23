# 0012. Harness drivers: native ACP plus a thin driver protocol

Accepted, 2026-12-13

**Decision:**
- Only `ruvi-mcp` and `ruvi-harness` are official AI plugins. The core has no messages between plugins and no plugin dependencies.
- Any ACP agent (`opencode acp`, Gemini CLI, Goose) works with no driver.
- Richer drivers live in their own repositories and speak `ruvi-harness-driver`, JSON-RPC over stdio, in any language. They add model lists, quotas, fork and rollback, and structured questions. A driver talks straight to its CLI or SDK, never through ACP.
- Drivers run under the `exec` grant. The plugin's data directory is never executable.
- `ruvi-harness` embeds an MCP server by sharing crate code with `ruvi-mcp`, with no runtime dependency. Its socket needs `listen-local`.

**Why:** the core stays generic, ACP covers most agents at once, and drivers can be released when a provider changes.

**Rejected:**
- Drivers as Ruvi plugins that depend on each other: adds dependencies, start order and routing to the core.
- Drivers over ACP: loses quotas, model lists, fork and rollback.
- Provider code inside `ruvi-harness`: ties it to every provider's releases.
