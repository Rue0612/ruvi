# Agent Worktrees (`:Harness`)

Agent worktrees are not built into Ruvi: they come from the
**ruvi-harness** plugin (<https://github.com/Rue0612/ruvi-harness>), which
owns one git worktree and branch per AI agent and runs each agent confined
to its own worktree (see `docs/decisions/0008-ai-harness-plugin.md` in the
repository).

## Installing it

Add it to `config.toml` and run `ruvi --sync` (or use `:Packages`):

```toml
[[plugin]]
name    = "ruvi-harness"
url     = "https://github.com/Rue0612/ruvi-harness"
version = "0.1"
allow   = ["ui", "exec", "git-write"]
```

`git-write` lets it create worktrees and branches and make checkpoint
commits, never change `.git` itself (`:help plugin-api`). Its own README
lists its commands and its `config` keys.

## Commands

The plugin adds `:Harness`:

- `:Harness new {name}` — Create a worktree on a new branch
  `ruvi/agent/{name}-{n}`, starting at your current `HEAD`.
- `:Harness list` (or just `:Harness`) — Show every agent of this repository.
- `:Harness open {id}` — Open the worktree in a new tab.
- `:Harness checkpoint {id} [message]` — Commit everything in the worktree to
  its branch.
- `:Harness remove {id}` — Remove the worktree and its branch, refusing when
  work would be lost; `:Harness discard {id}` throws that work away.

The plugin sandbox cannot delete a branch, so after `:Harness remove` it may
say to run `git branch -D ruvi/agent/{id}` yourself.

## Where worktrees live

In the plugin's data directory, outside the project, so the file tree, the
file picker and project search never list them:

```
~/.local/share/ruvi/plugin-data/ruvi-harness/worktrees/<project>-<hash>/<id>
```
