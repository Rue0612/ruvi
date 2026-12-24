# 0005. One Git worktree and one sandbox per AI agent

Accepted, 2026-12-12. Windows part superseded by 0006; ownership of worktrees by 0008.

**Decision:**
- Each agent gets a worktree on a new branch `ruvi/agent/<agent>-<n>`, outside the project. Git is the only record.
- Git runs with `Command::new("git")` and hooks disabled.
- Agents can't write `.git`, and they don't commit: the harness does. Removing a worktree refuses to lose work unless the user discards it.
- Each agent has its own tab, and its plugin only edits files under that worktree.
- The sandbox can write only the worktree, the plugin's data directory and a private temp directory. Network needs a grant.

**Why:** worktrees are cheap and merge with plain Git. Refs are shared, so an agent that wrote `.git` could move other branches.

**Rejected:**
- Worktrees inside the project: they fill search and the file tree.
- A full clone per agent: slow and heavy.
- A registry file: Git already records it.
- Windows AppContainer: too narrow for shells, Git and builds.
