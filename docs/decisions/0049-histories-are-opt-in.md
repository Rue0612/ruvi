# 0049. Histories are off unless turned on, and expire

Accepted, 2026-12-26

**Decision:** command lines, search patterns, file names, global marks, cursor positions and undo history stay on disk only when `[history.<name>]` turns them on. Each has `keep_days`, 30 by default, counted from the last use.
- **Off** means nothing is written and what was saved is erased, also what an older Ruvi saved.
- **The recent files list** (`<leader>s.`) needs `[history.files]`.
- **Within a session** they all work as before.
- **A `config.toml` Ruvi cannot understand** reads, writes and erases nothing: the defaults must not erase what the user turned on.
- **Migration:** `config_version` 3 moves `undofile = true` to `[history.undo]`.
- **Format:** the time of each entry is in `history.bin`; `state.bin` is unchanged.
- **Breakpoints** (`[history.breakpoints]`, 2026-12-29) have one file per project, erased when Ruvi hasn't closed in that project for `keep_days`. A condition or a message runs as code (decision 0059), so one that has it comes back turned off until the user has seen it and said yes.
- **Not covered:** recovery copies of unsaved changes, trusted folders and the log.

**Why:** any kept history is a record of what was worked on, more so one without an end.

**Rejected:**
- On by default, with a way to turn it off: the record exists before the user knows of it.
- One switch for all: undo history and search patterns are wanted by different people.
- Times inside `state.bin`: a new format that an older Ruvi would drop.
