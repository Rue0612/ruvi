# 0008. The AI harness is a plugin that owns worktrees and agents

Accepted, 2026-12-12. Daemon and sandbox split amended by 0015.

**Decision:**
- `ruvi-harness` is an external plugin that owns the worktrees, agents and threads. `:Agent` leaves the core.
- Agents speak ACP. Claude Code goes through a small Rust adapter on its `stream-json` mode, with no npm.
- Each agent is confined to its worktree, with `.git` read-only. The plugin makes the checkpoint commits.
- The core gains only generic calls: `tab/open`, `review/propose`, `editor/open` and `ui/confirm`.
- The orchestrator is an agent with extra `thread_*` tools.
- `agent-client-protocol` is a new dependency, so it needs approval (`AGENTS.md` rule 3).

**Why:** the core stays small and free of AI, and the plugin API stays generic.

**Rejected:**
- The harness in the core: grows it with AI code.
- A plugin over worktrees owned by the core: needs a large privileged API.

**Risks the plugin must handle:**
- Language servers run `build.rs` and macros, so agent code could run outside the sandbox. Settled in 0013.
- Crashes: lock a worktree while its agent runs, and unlock it when that process is dead. Never delete a dirty or unmerged one, and commit a snapshot before deleting.
- Claude Code's own worktree features must be off.
- Disk: limit how many finished worktrees and `target/` directories stay. Start language servers only when needed.
- Uninstalling offers to list and remove the worktrees.
- Ignored files such as `.env` are missing in a worktree: support `.worktreeinclude`.
- Ports, databases and containers are not isolated. `:help` must say so.
