# 0063. Plugins change only folders that Ruvi checked

Accepted, 2026-12-27. Adds to 0009.

**Decision:**
- **One project:** Ruvi resolves the project's folder once, when it opens. Every start of a plugin gets that folder, or the plugin doesn't start. A link in a plugin's data directory never chooses the project.
- **No links:** each path a plugin may change, or that is kept read-only inside one, is opened name by name without following links. Only the user's own links on the way to the project and to the data directory count.
- **Same file at the end:** the policy says which file each path is (device and inode). `ruvi --sandbox-exec` compares it with what it opens for Landlock, and with what bubblewrap mounted. It runs nothing when one differs, or when it gets a writable path without that.
- **Ruvi's own files** are checked against every one of those paths, on every start, and not only against the project.
- **A grant that can't be kept is not given:** the plugin starts without `git-write`, or with `project-read` in place of `project-write`, and the user is told why.

**Why:** a path is only a name, and what it leads to can change between two starts, or between the check and the use. The open file can't.

**Rejected:**
- Checking the path again before each start: leaves the time between the check and the use.
- Giving bubblewrap open files (`--bind-fd`): older versions don't have it, and passing them needs `unsafe` code.
- `openat2`: needs Linux 5.6, and opening name by name gives the same result.
- Asking the user when a folder changed: they can't tell which one is right. Restarting Ruvi resolves it again.
