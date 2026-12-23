# 0007. The AI bridge is a generic MCP plugin

Accepted, 2026-12-12

**Decision:** `ruvi-mcp` is an external plugin that speaks MCP to agents and the plugin API to Ruvi. The core has no MCP code.
- Agents run `ruvi-mcp connect`, which relays stdio to a Unix socket in the plugin's data directory (`0700`, same user only).
- The first connection of a client asks the user: once, always or no.
- Tools: `open_file`, `get_open_buffers`, `read_buffer`, `get_selection`, `get_diagnostics`, `propose_edit`, `show_message`. No shell.
- `propose_edit` always opens a review, unless the user sets `auto_accept = true`.
- The core gains only generic pieces: `editor/open`, `editor/diagnostics`, `review/propose`, `ui/confirm`, `SelectionChanged` and `listen-local`.

**Why:** the core stays small, MCP works with every agent, and every AI edit goes through one review UI.

**Rejected:**
- MCP in the core: AI is a plugin.
- Claude Code's VS Code WebSocket protocol: undocumented, for one agent only, and any update can break it.
