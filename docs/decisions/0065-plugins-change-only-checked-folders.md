# 0065. Plugins change only folders that Ruvi checked

Accepted, 2026-12-27. Adds to 0009.

**Decision:**
- **One project:** Ruvi resolves the project's folder once, when it opens. Every start of a plugin gets the folder at that real path, with the permissions of that project, or the plugin doesn't start. A link in a plugin's data directory never chooses the project, also when the user's shell went through it to that project, or named it from there: then plugins can't read or change the project, and its entry in `config.toml` gives nothing. When a way has more links or names than Ruvi follows, plugins get no permissions at all.
- **Permissions of one project** (`[[plugin.<name>.projects]]`) count by the path in `config.toml` and by where it leads. When that path goes through a link, other than on the way to the home folder, the entry only takes permissions away, next to a longer entry too. So does the entry of a folder when a link in it leads to a project outside it. The user is told.
- **No links:** each path a plugin may change, or that is kept read-only inside one, is opened name by name without following links. Only the user's own links on the way to the project, to the plugin and to its data directory count.
- **The repository** of a linked worktree is the one that names the project's real folder as its worktree. Git's pointer files are read only when they are short, plain files.
- **Folders of `$PATH`** given with `exec` are left out when a link in the project or in a plugin's data directory leads to them, or when they hold the home folder.
- **Same file at the end:** the policy says which file each path is (device and inode). `ruvi --sandbox-exec` compares it with what it opens for Landlock, and with what bubblewrap mounted. It runs nothing when one differs, or when it gets a path without that, other than the fixed system paths.
- **Ruvi's own files** are all it keeps in its data and state folders, except the plugins' data directories, so a new folder is protected without being listed.
- **These files,** the running `ruvi` and every link that leads to them are checked against every path a plugin may change, on every start, and not only against the project.
- **A grant that can't be kept is not given:** the plugin starts without `git-write`, or with `project-read` in place of `project-write`, and the user is told why.

**Why:** a path is only a name, and what it leads to can change between two starts, or between the check and the use. The open file can't.

**Rejected:**
- Leaving out an entry that goes through a link: one that takes permissions away would stop working.
- Checking the path again before each start: leaves the time between the check and the use.
- Giving bubblewrap open files (`--bind-fd`): older versions don't have it, and passing them needs `unsafe` code.
- `openat2`: needs Linux 5.6, and opening name by name gives the same result.
- Asking the user when a folder changed: they can't tell which one is right. Restarting Ruvi resolves it again.
