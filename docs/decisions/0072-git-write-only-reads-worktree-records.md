# 0072. `git-write` only reads the records of worktrees

Accepted, 2026-12-27. Changes what `git-write` opens (0009, 0013) for plugins and services (0069).

**Decision:**
- `git-write` opens `objects`, `refs` and `reftable` in `.git`. No symbolic link or pipe can be made in them, and nothing can be moved in from another folder. `worktrees/`, where Git keeps a record of each linked worktree, and `logs/` are only read, like the rest of `.git`.
- A plugin runs Git through a git directory of its own in its data directory. It has a `worktrees/`, a `logs/` and a `HEAD` of its own, and links to the project's `objects`, `refs`, `packed-refs`, `config`, `info` and `shallow`, much like Git's `git-new-workdir` script. Commits and branches are in the project as before.
- A worktree made that way can be opened as a project. `git-write` gives nothing there.

**Why:** a record can send Git to another config and other hooks. The user's worktrees and a plugin's had theirs in the same folder, and nothing in a record proves who made it. Now no rule has to tell them apart.

**What it costs:**
- A plugin that runs Git with the project's own `.git` has to change.
- `git worktree list` in the project doesn't show a plugin's worktrees, and Git doesn't stop the user from checking out a branch that one of them uses.
- Neither Git knows the other's worktrees when it cleans up. So a plugin never runs `gc` or `prune`, and turns off the automatic one. `git gc` in the project can delete a plugin's commit that no branch or tag has.
- A plugin with `git-write` can still break the repository: it can move or delete branches and commits, and change what a commit shows. Give it only to one you trust with them.
- `git push` into a plugin's git directory doesn't work, because Git moves the objects in from a folder beside them.
- This needs Landlock. With `project-write`, links can still be made in `objects` and `refs`: Landlock adds up the rights of a folder and those above it.

**Rejected:**
- Reading in each record whose worktree it is: a record is no proof.
- A list, kept by Ruvi, of who made each one: Ruvi can't see who makes one while a plugin runs.
- Ruvi making the worktrees when a plugin asks: a new API for what Git already does.
