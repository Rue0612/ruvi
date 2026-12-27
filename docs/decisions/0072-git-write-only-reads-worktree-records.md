# 0072. `git-write` only reads the records of worktrees

Accepted, 2026-12-27. Changes what `git-write` opens (0009, 0013) for plugins and services (0069).

**Decision:**
- `git-write` opens `objects`, `refs`, `logs` and `reftable` in `.git`. `worktrees/`, where Git keeps a record of each linked worktree, is only read, like the rest of `.git`. Landlock alone is enough for that.
- A plugin keeps the records of its own worktrees in its data directory: a git directory with a `worktrees/` and a `HEAD` of its own, and links to the project's `objects`, `refs`, `logs`, `packed-refs`, `config` and `info`. Git's own `git-new-workdir` script does the same. Commits and branches are in the project as before.

**Why:** a record can send Git to another config and other hooks. The user's worktrees and a plugin's had theirs in the same folder, and nothing in a record proves who made it. Now no rule has to tell them apart.

**What it costs:**
- A plugin that runs `git worktree add` on the project's `.git` has to change.
- `git worktree list` in the project doesn't show a plugin's worktrees, and Git doesn't stop the user from checking out a branch that one of them uses.
- `git gc` in the project doesn't know them either: a commit that no branch or tag has can be deleted.

**Rejected:**
- Reading in each record whose worktree it is: a record is no proof.
- A list, kept by Ruvi, of who made each one: Ruvi can't see who makes one while a plugin runs.
- Ruvi making the worktrees when a plugin asks: a new API for what Git already does.
