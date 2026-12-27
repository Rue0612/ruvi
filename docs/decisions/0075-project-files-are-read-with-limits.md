# 0075. Ruvi reads a project's files with limits

Accepted, 2026-12-27.

**Decision:**
- What Ruvi reads in a project by itself goes through `ruvi_core::sandbox::read_small`: only a plain file, also through a link, and only up to a size that the caller names. Anything else counts as no file.
- A program that Ruvi runs and waits for in a project, such as Git, goes through `ruvi_core::timed`. It has a time limit and, on Linux, 1 GiB of memory. It ends with everything it started, also when Ruvi closes.
- An `.editorconfig` with sections that take too long to match counts as none. The limit is on `{}`, commas and `*`, and is far above what real projects have.
- The search for files leaves out a folder whose ignore rules can't be read to an end. When they are in the project's own folder or around it, no ignore rules count. A folder with such a name, or a link to `/dev/null`, is no rules.

**Why:** a project can come from anybody, and agents and plugins write in it. Opening a file must not wait for what the project holds, or fill the memory.

**Limits:**
- The `ignore` crate opens the files with rules by itself, right after Ruvi looked at them. One that is replaced in between is not noticed; this is on a thread of its own.
- A Git that Ruvi started stays when Ruvi is killed, not closed.
- Elsewhere than on Linux, Git has only the time limit.

**Rejected:**
- A thread with a time limit for each read: the thread stays behind, and a crash in it ends Ruvi.
- A matcher of our own for `.editorconfig`: more code to keep right than a limit.
