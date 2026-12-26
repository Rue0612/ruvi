# 0048. Every open file is a tab, with one preview tab

Accepted, 2026-12-26

**Decision:** as in VS Code, an open file always has a tab. There are no hidden buffers.
- Opening a file that is already open goes to its tab.
- Closing the tab closes the file, and asks first if there are unsaved changes.
- `:bn` and `:bp` walk the tabs.
- A file you only look at uses the one preview tab, which the next such file takes over. Editing or pinning it makes it a normal tab.
- A tab can still be split.

This extends 0004, which opens new windows in tabs, to files. It departs from Neovim's hidden buffers on purpose.

**Why:** what is open is what you see in the tabs, and looking around does not pile tabs up.

**Rejected:**
- Hidden buffers, as in Neovim: files stay open with nothing on screen to show it.
- A tab for every file, with no preview tab: tabs pile up while you only look around.

**Open:**
- What a file opened in the background gets, by a plugin, an agent or an LSP rename.
- What `:split` does, since 0004 opens it in a new tab and a file now has one tab.
- Whether the tabline, off by default today, turns on.
- How to pin a tab.
- The defaults of the two options in `T3.7`, saving automatically and closing old files, and what makes a file old.
