# Agent Worktrees (`:Agent`)

Ruvi gives every AI agent its own git worktree and branch, so several agents
can change the same project at once without touching each other or your
checkout. This page covers creating and removing those worktrees. Running an
agent inside its worktree, its sandbox, and reviewing and merging its work
come in later releases (see `docs/decisions/0005-agent-worktrees.md` in the
repository).

## Commands

- `:Agent new {name}` — Create a worktree for agent `{name}` on a new branch
  `ruvi/agent/{name}-{n}`, starting at your current `HEAD`. `{n}` is the
  smallest free number, so `:Agent new claude` twice gives `claude-1` and
  `claude-2`. Names use `a-z`, `0-9` and `-` (at most 32 characters).
- `:Agent list` (or just `:Agent`) — Show every agent of this repository.
  An agent whose worktree folder was deleted by hand is shown as
  "worktree gone, branch kept": its committed work is still on its branch.
- `:Agent remove {id}` — Remove the worktree `{id}` (for example `claude-1`)
  and its branch. It refuses when the worktree has uncommitted changes or the
  branch has commits that your current branch does not have, so no work is
  lost.
- `:Agent discard {id}` — Like `:Agent remove`, but throws away uncommitted
  changes and unmerged commits.

Each command runs in the background; the result shows on the command line.

## Where worktrees live

Worktrees are created outside the project, in Ruvi's data directory:

```
~/.local/share/ruvi/worktrees/<project>-<hash>/<id>
```

so the file tree, the file picker and project search never list them. The
directories are readable only by you. Every worktree of a repository shares
the same folder, even when Ruvi is started inside one of them.

Git is the only record: Ruvi reads `git worktree list` and the
`ruvi/agent/*` branches, and stores nothing else. Repository hooks and a
`core.fsmonitor` program set in the repository's config do not run when Ruvi
creates, checks or removes an agent worktree.

## Requirements

`git` 2.31 or newer in `PATH`, and a project with at least one commit.
