# 0013. Plugin API v1: security limits, review, flow and project config

Accepted, 2026-12-13. Settles the `tab/open` question of 0008. Where language servers start is superseded by [0035](./0035-language-servers-and-worktrees.md).

**Decision:**
- **`tab/open`** needs `ui`. Its root is the plugin's data directory, the project or one of its worktrees. Language servers start there only if the root, a parent in the same repository, or a worktree's main repository is trusted; otherwise Ruvi asks.
- **`editor/open`** needs `ui` and `project-read`. The path must be in the project, the plugin's data directory, one of its tabs or an open buffer. A flow card that opens a file needs the same.
- **`review/*`** needs `review`. Proposing or updating a review also needs `project-read`, because Ruvi loads the files it names (changed 2026-12-27; it was only `review`). Side by side and inline share one state. Each accepted file is one undoable transaction, refused if the file changed.
- **`ui/flow/*`** needs `ui`. One primitive covers tutorials (`step`) and maps (`map`), with cards that point at code and text answers.
- **`ui/confirm`** needs `ui`, with 1 to 9 choices. The title always starts with `Plugin <name>: `, so it can't pose as Ruvi. (Since [0099](0099-one-look-for-every-box.md), `Plugin <name>` is beside the title.)
- **`listen-local`** is the only way to create a Unix socket, and only in the data directory (`0700`).
- **`git-write`** opened the data directories of `.git`. Removed by [0072](./0072-plugins-never-change-git-data.md).
- **Project overrides** (`[[plugin.<name>.projects]]`) live only in the user's `config.toml`. A file in the repository can't grant anything.
- **Login files:** v1 passes only the variables named in `env`. Mounting a CLI's login directory needs its own decision.

**Why:** each limit closes a way around the sandbox, while trusted repositories work with no extra questions.

**Rejected:**
- A socket relay in the core, or local TCP: weaker isolation and more to attack.
- Starting language servers on every `tab/open`: runs agent code outside the sandbox. Never starting them: hurts trusted worktrees.
- `editor/open` with only `ui`: a plugin could read any file through the core.
- `review/propose` with only `review`: a review shows project files, so it follows the rule of `editor/open`.
- Separate calls for tutorials and maps, or separate state per review view: duplicate code.
- Overrides in a repository's `ruvi.toml`: an untrusted repository could raise permissions or leak secrets.
