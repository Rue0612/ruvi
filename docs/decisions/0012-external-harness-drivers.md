# 0012. External AI harness drivers: native ACP plus thin JSON-RPC driver protocol

- Status: accepted
- Decided by: Rue, 2026-12-13

## Context
Decision 0008 made `ruvi-harness` an external Ruvi plugin that owns worktrees,
agents and threads, and speaks to agents over ACP. Standard ACP lets any
ACP-capable agent work out of the box, but provider-specific CLIs and SDKs
(such as OpenCode, Antigravity or Claude Code) also expose richer features
that base ACP does not cover well: model catalogs and context-window metadata,
quotas and rate limits, fast fork and rollback, structured elicitation and
provider-specific CLI quirk handling.

At the same time, Ruvi should not grow a plugin dependency graph or
inter-plugin IPC in core just to connect provider plugins to `ruvi-harness`
and `ruvi-mcp`, nor should `ruvi-harness` absorb every vendor's SDK and CLI
churn into one monolithic repository.

## Decision
- **Only two official AI plugins live as Ruvi `[[plugin]]` entries:**
  `ruvi-mcp` (0007) and `ruvi-harness` (0008). Ruvi core has no inter-plugin
  IPC and no plugin dependency graph in `ruvi-plugin.toml` or `packages.lock`.
- **`ruvi-harness` exposes two agent entry points:**
  1. **Native standard ACP:** any ecosystem ACP agent (for example
     `opencode acp`, Gemini CLI or Goose) plugs in directly and works out of
     the box with no driver required.
  2. **A thin JSON-RPC stdio driver protocol (`ruvi-harness-driver`):** rich
     out-of-tree drivers live in separate repositories (`ruvi-opencode`,
     `ruvi-antigravity`, future `ruvi-claude`, and community drivers in any
     language). Each driver talks directly to its underlying CLI or SDK
     (never as an ACP-over-ACP proxy) and exposes richer capabilities: model
     catalogs and context windows, quotas and rate limits, fast fork and
     rollback, structured elicitation, and isolation of provider CLI quirks.
- **Execution and W^X:** Drivers installed on `$PATH` run under
  `ruvi-harness`'s `exec` grant while the plugin's `dataDir` remains
  non-executable (W^X).
- **Embedded MCP server:** `ruvi-harness` embeds its own MCP server by reusing
  shared Rust crate code with `ruvi-mcp` at compile time, with no runtime
  dependency on `ruvi-mcp` and no core socket relay. When it binds a Unix
  socket in its `dataDir`, it uses the `listen-local` capability (0013).

## Rationale
- Keeps Ruvi core and its plugin host small and generic: no dependency
  resolver, no inter-plugin routing, and no extra trust boundaries.
- Native ACP gives immediate compatibility with the broader agent ecosystem
  without writing a custom driver first.
- A thin stdio JSON-RPC driver protocol lets out-of-tree drivers be written in
  any language, release independently when vendor CLIs change, and expose
  provider-native metadata and controls without paying ACP-over-ACP lossiness.
- Compile-time crate sharing between `ruvi-mcp` and `ruvi-harness` avoids
  duplicating MCP server logic without coupling the two plugins at runtime.
- Requiring drivers on `$PATH` preserves non-executable `dataDir` (W^X) inside
  the plugin sandbox.

## Alternatives rejected
- **Making `ruvi-opencode` or `ruvi-antigravity` Ruvi `[[plugin]]` entries
  that depend on `ruvi-mcp` and `ruvi-harness` via inter-plugin IPC:** adds a
  plugin dependency graph to `ruvi-plugin.toml`/`packages.lock`, startup
  ordering and inter-plugin routing to core, enlarging the host and its
  security surface.
- **ACP-only drivers (ACP-over-ACP proxy):** loses or awkwardly tunnels
  provider capabilities such as model catalogs, context windows, quotas and
  rate limits, fast fork/rollback and structured elicitation, while adding an
  unnecessary translation layer.
- **Baking provider-specific integrations into `ruvi-harness`:** couples
  `ruvi-harness` to every vendor CLI's release cadence and quirks, grows its
  dependencies, and prevents community drivers in other languages.

Complements 0008-ai-harness-plugin.md.
