# 0094. Debuggers have their own list

Accepted, 2026-12-29

**Decision:**
- The debuggers Ruvi installs are in `debuggers.toml`, apart from the language servers of `servers.toml`, and in their own folder.
- The list is part of Ruvi. No file of the user or of a project adds to it.
- Ruvi runs only the version it pins, an official release checked by SHA-256. A Ruvi that pins another one asks to install again.
- `packages.lock` doesn't mention debuggers. Only the current version is kept.

**Why:** Ruvi starts by itself the servers that `servers.toml` lists. In another list, a debugger can't become one of them by mistake. The version comes with Ruvi, so a lock would repeat it, and an older Ruvi refuses a `packages.lock` with fields it doesn't know.

**Rejected:**
- A `[[debugger]]` section in `servers.toml`: an older Ruvi refuses the user's whole file when it finds one.
- A `kind` field on each server: every place that reads the list would have to check it.
- The previous version kept for a rollback, as for servers: Ruvi wouldn't run it, and it takes over 100 MB.
