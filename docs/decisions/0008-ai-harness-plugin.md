# 0008. The AI harness is a plugin that owns worktrees and agents

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
The harness (an orchestrator, threads, one agent per worktree) is large.
ARCHITECTURE.md planned it as a built-in `agent_harness.rs`, and PR 77 put
the worktree manager and `:Agent` in core (decision 0005). Giving a plugin a
big privileged API over core-owned worktrees was the other option.

## Decision
- The harness is an external plugin that OWNS the worktrees, the agents and
  the threads. `WorktreeStore` and `:Agent` move out of core into it.
- Agents are spoken to over ACP. Agents with native ACP plug in directly;
  Claude Code goes through our own small Rust adapter on its documented
  `stream-json` headless mode (no npm, see AGENTS.md).
- Each agent is narrowed with stacked Landlock to its own worktree, with
  `.git` read-only (the sandbox policy of 0005 and 0006 still holds).
- The plugin needs the grants `exec`, `network`, `ui`, `editor-read`,
  `review` and a narrow `git-write` for `git worktree add`.
- Core gains only generic pieces shared with the bridge (0007):
  `tab/open {root}` (a tab whose file tree, picker and LSP root is a
  directory the plugin owns), `review/propose`, `editor/open` and
  `ui/confirm`. Nothing agent-specific enters the plugin API.
- The orchestrator is an agent that also gets `thread_*` tools through the
  bridge.
- `agent-client-protocol` is a new dependency, and needs Rue's approval when
  it is added (AGENTS.md, dependency policy).

## Rationale
Core stays small and AI-free, the plugin API stays generic, and the extra
process hop costs about 0.5 microseconds per message (decision 0001
benchmark). The code is moved, not rewritten.

## Alternatives rejected
- Harness in core, like the LSP client: grows core with AI code.
- Harness plugin over core-owned worktrees: needs a large privileged API,
  which is more attack surface and more protocol to freeze.

Supersedes ARCHITECTURE.md's built-in `agent_harness.rs` and the core part
of 0005 (where the worktree manager lives).
