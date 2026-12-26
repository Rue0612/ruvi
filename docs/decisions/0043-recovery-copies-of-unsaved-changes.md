# 0043. Recovery copies of unsaved changes

Accepted, 2026-12-26

**Decision:** Ruvi keeps a copy of a file's unsaved changes and offers it after a crash, as Neovim does with swap files.
- **When:** at most 2 seconds after a change, on a thread of its own. Saving, undoing every change, closing the file or quitting removes the copy.
- **Where:** `~/.local/share/ruvi/recovery/`, private to the user. Each session has its own copy of a file, so none replaces one left by a crash.
- **On opening a file with a copy, Ruvi asks**, with Neovim's answers: recover, open read-only, edit anyway or delete the copy. Recovering is one change that `u` undoes, and the copy stays until the text is saved.
- **A copy of a Ruvi that still runs** is only named in a message.
- **`swapfile = false`** writes no copies.

**Why:** a crash must not lose work, and a message on the command line is easy to miss.

**Rejected:**
- A message and `:recover`: the user has to notice it and know the command.
- One copy per file: two open Ruvis, or a new session after a crash, would replace each other's.
- Neovim's Quit and Abort answers: the file is already on screen, and `:q` closes it.
- A letter for "Delete the copy": a key typed before the question shows could lose the changes.
