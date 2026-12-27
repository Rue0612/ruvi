# 0069. A plugin's service has its own section and its own sandbox

Accepted, 2026-12-27. Uses 0009, 0034 and 0065.

**Decision:**
- **Its own section:** `[plugin.<name>.service]` in `config.toml` has the service's `allow`. Without the section the service doesn't run. The plugin never gets what is in it, and the service never gets the plugin's `allow`. The capability `service` goes away.
- **What it needs** is `request` in the manifest's `[service]`: `project-read`, `project-write`, `exec` or `listen-local`. One that isn't allowed stops the start, with the line to write.
- **Projects:** an entry of `projects` can replace the list, and can't add a service. One that replaces `allow` and says nothing of the service turns it off there.
- **One service for each plugin and project,** each in a sandbox that never reaches another project. The project is the Git repository around the open folder, when it is a real one and the user's own. It starts only when the open folder, every folder inside the project and the repository of a linked worktree are given all that the service has.
- **Never a project:** the home folder, Ruvi's folders and logs, other plugins' data, a folder that holds `config.toml`, `/tmp` and other folders of sockets, Git's own data, and what a link in a plugin's folder leads to. The same goes for the repository of a linked worktree, which is looked up once. After the folder is open, no link in its place is followed.
- **Two folders** in the plugin's data directory: `projects/<key>/`, its own, and `shared/`. The key is the start of the SHA-256 of the project's real path. Ruvi makes them without following links, because the plugin can write around them.
- **Its settings** are a file with the plugin's table alone, already resolved for the project, in a folder that neither the plugin nor the service can change.
- **What runs:** its files, the plugin's sidecars and their programs, and with `exec` the same programs as a plugin and what it builds in its own folder. `shared/` is left out, which stops accidents and not a hostile service: it can copy a program from there.
- **Bubblewrap and Landlock are both required.** No key changes that.
- **Its socket** is where only Ruvi writes, not in the service's folder, because Ruvi checks who connects.

**Why:** a service goes on when nobody looks at it and can hold the work of AI agents, so a stolen release or a bug in it must not reach the user's keys, files or other projects. A section shows who gets each permission.

**Limits:** in a linked worktree, `project-read` reads all of the main repository's `.git`, with the commits of every branch. Services of one plugin can affect each other through `shared/`. Dotfiles with `config.toml` in them have no service. A service can connect to a Unix socket inside its project, or in the main repository's `.git` with `project-read` in a linked worktree. With `project-write` it can change nested repositories, and create a `.git` where there is none. `env` and `sites` are the plugin's, for both.

**Rejected:**
- `git-write` for a service: it would move the user's branches. A service keeps its commits in a repository in its own folder.
- The words in the plugin's `allow`: they would say that the plugin's window can run programs.
- `service` alone giving everything: the user wouldn't see what it can do.
- One service for all projects, with a worker for each: more code for a wider reach.
- Starting without a missing permission, as plugins do: it would fail later, with a worse message.
- The whole `config.toml`: it has the other plugins' tables and other projects' paths.
