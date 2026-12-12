# 0007. The AI bridge is a generic MCP plugin

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
Rue wants Claude Code, and other agents, to drive Ruvi (open files, read
diagnostics, propose edits) while Rue reviews every change. Claude Code
starts its own MCP servers, and Ruvi starts its own plugins, so the two need
a meeting point. ARCHITECTURE.md planned an `mcp` stdio bridge inside
`ruvi-protocols`/core.

## Decision
- The bridge is an external plugin, `ruvi-mcp`, speaking MCP to agents and
  the plugin API to Ruvi. Core has no MCP code and does not depend on `rmcp`
  for this.
- The plugin listens on a Unix socket in its own data dir (directory mode
  0700, same user only). A relay mode of the same binary, `ruvi-mcp connect`
  (stdio to socket), is what agents launch, for example
  `claude mcp add ruvi -- ruvi-mcp connect`.
- The first connection of a client asks the user (once / always / no).
- Tools: `open_file`, `get_open_buffers`, `read_buffer`, `get_selection`,
  `get_diagnostics`, `propose_edit`, `show_message`. No shell tool.
  `propose_edit` always goes through core's review diff tab unless the user
  sets `auto_accept = true` in the plugin's config.
- Core gains only small generic plugin API pieces: `editor/open`,
  `editor/diagnostics`, `review/propose`, `ui/confirm`, a `SelectionChanged`
  event and a `listen-local` capability (a Unix socket in the plugin's data
  dir only).

## Rationale
Core stays small and free of AI code. MCP over stdio is documented, stable
and works with every agent, not just Claude Code. Review stays in core, so
every source of AI edits uses one UI.

## Alternatives rejected
- MCP bridge built into core: a bigger core, against "AI is a plugin".
- Imitating Claude Code's VS Code WebSocket protocol
  (`~/.claude/ide/<port>.lock`): undocumented, Claude-only, and it can break
  on any update.
