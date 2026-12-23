# Agent Worktrees (`:Harness`)

They come from the [ruvi-harness](https://github.com/Rue0612/ruvi-harness) plugin. Each AI agent gets its own Git worktree and branch, and can only write there. Its README lists all commands and options.

## Install

Add it to `config.toml` and run `ruvi --sync`:

```toml
[plugin.ruvi-harness]
url     = "https://github.com/Rue0612/ruvi-harness"
version = "0.1"
allow   = ["ui", "exec", "git-write"]
```

## Commands

- `:Harness new {name}` — New worktree on the branch `ruvi/agent/{name}-{n}`, from your `HEAD`
- `:Harness list` (or just `:Harness`) — List the agents of this repository
- `:Harness open {id}` — Open the worktree in a tab
- `:Harness checkpoint {id} [message]` — Commit everything in the worktree
- `:Harness remove {id}` — Remove the worktree and branch, unless work would be lost; `:Harness discard {id}` removes them anyway

The sandbox can't delete branches, so you may need to run `git branch -D ruvi/agent/{id}` yourself.

Worktrees live outside the project, in `~/.local/share/ruvi/plugin-data/ruvi-harness/worktrees/<project>-<hash>/<id>`.
