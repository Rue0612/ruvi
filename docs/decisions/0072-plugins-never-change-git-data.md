# 0072. Plugins never change a project's Git data

Accepted, 2026-12-27. Removes `git-write` (0013), so 0009 has no exception.

**Decision:**
- The capability `git-write` goes away. No capability lets a plugin or its service change the project's `.git`, or the repository of a linked worktree. `project-read` reads `.git`. In a linked worktree, only a service reads the repository too (0069).
- A plugin that makes commits keeps them in a repository of its own, in its data directory. The user brings the work over, or Ruvi does it through a review.
- `config_version` 6 removes the word from older files (0026). In a current file or a plugin's manifest it is an error that says what to do.

**Why:** the repository is the user's, and a plugin that needs commits can have its own. One rule without exceptions is easier to check and to explain.

**Limits:** without bubblewrap, `project-write` still opens `.git`, and Ruvi warns (0009). A repository elsewhere in the project is a part of the project like any other. In a linked worktree, a plugin can't clone the repository.

**Rejected:**
- Opening some folders of `.git`: more rules, for something no plugin needs.
- Ruvi making commits when a plugin asks: a new API for what a repository of its own already does.
