# 0143. `gx` asks before it opens a page

Accepted, 2026-12-31.

**Decision:**
- **`gx` follows the rules of `browser/open`** ([0056](./0056-ruvi-opens-the-browser.md)): only `https` addresses whose site can't be mistaken for another, no shell, and the browser starts outside the project.
- **It asks every time,** with the site and the whole address. "Open" is selected first, since the user has just typed `gx`; for a plugin it is "Don't open".
- **It opens web pages only.** A file is for `gf`.
- `:marks` and `:jumps` are shown and not kept, like `:reg` ([0138](./0138-registers-are-shown-and-not-kept.md)).
- `:enew` opens a tab, as every file has one ([0048](./0048-every-file-is-a-tab.md)), so it never asks about unsaved changes. The old file of `:saveas` doesn't stay in the list of open files.
- **`A` after `$` in Visual mode appends at the end of the line** (`v$A`). Neovim 0.13 writes before the last letter there, which nobody asks for. The rest of `v$` is as in Neovim: it selects the line break too.

**Why:** the text may be anyone's: a repository, a log, what an agent wrote. A link's text can name one site and its address another, and an address can carry data out. The question shows where the key really leads.

**Rejected:**
- Opening at once, as Neovim does: see above.
- Handing any name to the system's opener, as Neovim does for files: that may run a program for a file of the project.
- `http` pages: anyone on the network can read or change them.
