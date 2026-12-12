# 0005. One git worktree and one sandbox per AI agent

- Status: accepted (Windows part superseded by 0006; where the worktree manager lives superseded by 0008)
- Decided by: Rue, 2026-12-12

## Context
Ruvi will run several AI agents at once. They must write on different
branches at the same time without touching each other or the user's
checkout, and each must be confined to its own files.

## Decision
- Each agent run gets a git worktree on a new branch `ruvi/agent/<agent>-<n>`
  from the current `HEAD`, created outside the project in
  `<data_dir>/worktrees/<project>-<hash>/<id>`. Git (`git worktree list` and
  the branch prefix) is the only record; no new on-disk format.
- Git is driven with `Command::new("git")` (as ARCHITECTURE.md planned for
  `worktree add/remove`), with hooks disabled.
- Agents never write `.git`: their sandbox makes it read-only, and Ruvi (not
  the agent) makes the commits on the agent's branch. Removing a worktree
  refuses to lose uncommitted or unmerged work unless the user discards it.
- In the editor each agent gets its own tab; a plugin bound to a worktree may
  only edit buffers under that worktree. The shared-session state owner owns
  the worktree registry.
- Sandbox: one policy (read-write only on the worktree, the plugin's data dir
  and a private temp dir; `.git` and toolchains read-only; network only when
  granted) with one backend per OS: Landlock (`landlock` crate) on Linux,
  `sandbox-exec` with a generated profile on macOS. Native Windows: Job
  Object limits only (`win32job`), with a clear warning; full file/network
  isolation on Windows is a separate, later decision. (Rue is considering
  WSL as the Windows path instead; a later record settles that.)

## Rationale
Worktrees share one object store, so they are cheap and merge back with
plain git. Keeping them outside the project keeps the file tree, picker and
search clean and gives the sandbox one simple root. Shared refs are why the
agent cannot write `.git`: otherwise it could move other branches.

## Alternatives rejected
- Worktrees inside the project (`.ruvi/worktrees`): pollute search and
  tools, and need ignore rules in every repo.
- Full clones per agent: slow and heavy; merging back needs remotes.
- A Ruvi-owned registry file: duplicates what git already records.
- Windows AppContainer: too narrow for shells, git and builds (OpenAI found
  the same building the Codex Windows sandbox); full Windows isolation needs
  `unsafe` FFI and admin setup, so it waits for its own decision.
