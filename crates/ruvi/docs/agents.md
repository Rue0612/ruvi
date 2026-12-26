# Agent Worktrees (`:harness`)

They come from the [ruvi-harness](https://github.com/Rue0612/ruvi-harness) plugin. Each AI agent gets its own Git worktree and branch, and can only write there. Its README lists all commands and options.

## Install

Add it to `config.toml` and run `ruvi --sync`:

```toml
[plugin.ruvi-harness]
url     = "https://github.com/Rue0612/ruvi-harness"
version = "0.1"
allow   = ["ui", "review", "editor-read", "project-read", "listen-local"]
```

Its daemon must be running: start `ruvi-harnessd` first.

## Commands

- `:harness` (or `<leader>hn`) — Start screen: write what you want, and a new agent starts on it. With `home = "ruvi-harness"`, it is also Ruvi's first screen (`:help home`)
- `:harness chat` (or `<leader>hc`) — List this project's chats. `<CR>` goes on with one, also after its agent ended, and `d` deletes it for good
- `:harness new {name}` — New worktree on the branch `ruvi/agent/{name}-{n}`, from your `HEAD`
- `:harness list` — List the agents of this repository
- `:harness open {id}` — Open the worktree in a tab
- `:harness checkpoint {id} [message]` — Commit everything in the worktree
- `:harness remove {id}` — Remove the worktree and branch, unless work would be lost; `:harness discard {id}` removes them anyway

Worktrees live outside the project, in `~/.local/share/ruvi/plugin-data/ruvi-harness/worktrees/<project>-<hash>/<id>`.
