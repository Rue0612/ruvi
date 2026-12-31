# 0075. Ruvi reads a project's files with limits

Accepted, 2026-12-27.

**Decision:**
- What Ruvi reads in a project by itself goes through `ruvi_core::sandbox::read_small`: only a plain file, also through a link, and only up to a size that the caller names. Anything else counts as no file.
- A program that Ruvi runs and waits for in a project, such as Git, goes through `ruvi_core::timed`. It has a time limit and, on Linux, 1 GiB of memory. It ends with everything it started in its own process group, also when Ruvi closes.
- Ruvi matches the patterns of an `.editorconfig` itself (`editorconfig_glob.rs`), in a time that grows only with the lengths of the pattern and the path. Its settings are read by `editorconfig.rs` (decision 0091).
- The search for files leaves out a folder whose ignore rules can't be read to an end. When they are in the project's own folder or around it, no ignore rules count. A folder with such a name, or a link to `/dev/null`, is no rules.

**Why:** a project can come from anybody, and agents and plugins write in it. Opening a file must not wait for what the project holds, or fill the memory.

**Limits:**
- The `ignore` crate opens the files with rules by itself, right after Ruvi looked at them. One that is replaced in between is not noticed; this is on a thread of its own.
- A Git that Ruvi started stays when Ruvi is killed, not closed.
- Elsewhere than on Linux, Git has only the time limit.

**Rejected:**
- A thread with a time limit for each read: the thread stays behind, and a crash in it ends Ruvi.
- Limits on the patterns that `ec4rs` gets: it goes back over the path for every `{}` and `*`, writes out every character of `[a-z]`, and calls itself for groups in groups. Each limit missed a case, and together they refused patterns of real projects.
