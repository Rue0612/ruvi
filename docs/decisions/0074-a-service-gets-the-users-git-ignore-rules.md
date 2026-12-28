# 0074. A service gets the rules of the user's global Git ignore file

Accepted, 2026-12-27. Adds to 0069.

**Decision:**
- A service with `project-read` or `project-write` gets a copy of the rules in the user's global Git ignore file. Its path is in `RUVI_SERVICE_IGNORE`. It is beside the service's `config.toml`, the service can only read it, and Ruvi writes it again at each start.
- Ruvi asks Git for `core.excludesFile`, and uses only what the user's or the system's config says, `includeIf` too. Without the setting it is Git's default file.
- With no rules the copy is empty. When the rules can't be read, or are larger than 1 MiB, the service doesn't start and the message says why.
- The sandbox never shows `~/.gitconfig` or the file itself.

**Why:** a service that copies the project, such as one that works on a copy, must leave out what the user told Git to ignore everywhere. Those files are often private, and in the sandbox nothing said that they are ignored.

**Safety:**
- The project's own Git config doesn't count: a repository from somebody else could name any file of the user there. Neither does a path relative to the project.
- A link in the project or in a plugin's data on the way to the file stops the start. Links of the user elsewhere are followed.
- Ruvi runs only a `git` that nobody but root can replace. It has 4 seconds, because it reads the project's config too, which can name a file that never ends. Then Ruvi ends it, and the service doesn't start.
- When the project or a folder around it has a `.git`, Git must accept that repository, and it must be the one Ruvi found, if it found one. Git skips the `includeIf` parts for a repository that it refuses, and only warns, so the service doesn't start then.
- Without such a `git`, a Git config of the user or the system stops the start.

**Limits:**
- The service sees the rules, so also the names in them.
- A change of the rules counts from the service's next start.
- `GIT_CONFIG_GLOBAL` and the other variables of Git don't count.
- As for Git, a `~/.gitconfig` that the user can't open counts as none.
- Who can change the folder with the user's ignore file chooses the rules. A plugin with `project-write` in the user's dotfiles can put a link to another file there, and a service of another project gets a copy of that file. Ruvi can't tell this link from one of the user's.

**Rejected:**
- Showing `~/.gitconfig` in the sandbox: it can hold secrets.
- Reading Git's config in Ruvi: includes and conditions would have to work as in Git.
- Starting without the rules and a warning: the private files would be copied before anybody reads it.
