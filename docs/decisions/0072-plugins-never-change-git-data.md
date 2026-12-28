# 0072. Plugins never change a project's Git data

Accepted, 2026-12-27. Removes `git-write` (0013), so 0009 has no exception.

**Decision:**
- The capability `git-write` goes away. No capability lets a plugin or its service change the project's `.git`, or the repository of a linked worktree. `project-read` reads `.git`. In a linked worktree, only a service reads the repository too (0069).
- A plugin that makes commits keeps them in a repository of its own, in its data directory. The user brings the work over, or Ruvi does it through a review.
- Where Git's data can't be kept from a plugin that writes, plugins only read the project, and a service that needs `project-write` doesn't start: a project in that data, one whose `.git` leads through another place in the project or can't be read clearly, and a linked worktree that holds its repository deeper than in its first level.
- `config_version` 6 removes the word from older files (0026). In a current file or a plugin's manifest it is an error that says what to do.

**Why:** the repository is the user's, and a plugin that needs commits can have its own. One rule without exceptions is easier to check and to explain.

**Limits:** without bubblewrap, `project-write` still opens `.git`, and Ruvi warns (0009). A hook that leads to a file of the project (`core.hooksPath`, or a link to that one file) runs what plugins may write, as the project's build does. A repository elsewhere in the project is a part of the project like any other. In a linked worktree, a plugin can't clone the repository.

**Rejected:**
- Opening some folders of `.git`: more rules, for something no plugin needs.
- Ruvi making commits when a plugin asks: a new API for what a repository of its own already does.
