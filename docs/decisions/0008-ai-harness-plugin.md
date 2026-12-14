# 0008. The AI harness is a plugin that owns worktrees and agents

- Status: accepted (daemon & sandbox split amended by 0015)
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
  `.git` read-only (the sandbox policy of 0005 and 0006 still holds). The
  plugin, not the agent, makes the checkpoint commits on the agent's branch
  (0005 said "Ruvi"), and the plugin owns the worktree registry (0005 said
  the shared-session state owner). Git stays the only record.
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

## Risks to handle in the plugin PRs
None of these reverts the decision. Research on how Zed, Cursor, Codex,
VS Code, Claude Code and external orchestrators do it found this shape
(an external tool owns worktrees, the editor shows folders and diffs) is a
common pattern, and the same one Zed uses with container-use.
- **Agent-written code runs in Ruvi's LSP (most important).** Language
  servers such as rust-analyzer run `build.rs` and proc macros, so code an
  agent wrote would run outside the agent's sandbox. A tab opened with
  `tab/open {root}` by a plugin needs a restricted mode (no LSP, no project
  config) until the user trusts it, or its LSP must run inside the agent's
  sandbox. Rue decides which, in the PR that adds `tab/open`.
- **Crash cleanup.** Lock each worktree (`git worktree lock --reason <pid>`)
  while its agent runs; on plugin start, unlock those whose pid is dead.
  Never delete a dirty or unmerged worktree; commit a snapshot to the branch
  before deleting; cap how many finished worktrees are kept. Uninstalling the
  plugin offers to list and remove its worktrees.
- **Claude Code's own worktree features.** Start Claude Code in the plugin's
  worktree without `--worktree`, and turn off or redirect its worktree
  isolation (`EnterWorktree`, subagent `isolation: worktree`), which would
  fail on the read-only `.git` anyway.
- **Disk use.** A Rust `target/` per worktree is several GB: set a retention
  limit and clean up. Start a language server per worktree tab lazily only.
- Ignored files such as `.env` are absent from a new worktree: support a
  `.worktreeinclude` file (same name and syntax as Claude Code and Codex).
- Ports, databases and containers are not isolated per worktree; document
  this in `:help`.

Supersedes ARCHITECTURE.md's built-in `agent_harness.rs` and the core part
of 0005 (where the worktree manager lives).
