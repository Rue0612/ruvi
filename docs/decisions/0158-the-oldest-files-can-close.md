# 0158. The oldest files can close by themselves

Accepted, 2027-01-01

**Decision:** `max_file_tabs` is the most tabs of files that stay open. With more, those used longest ago close. `0`, the default, is no limit.
- **Old** is a place in the order of use, the one `<S-Tab>` walks, not a time.
- **Never closed:** the current tab, a file with unsaved changes, one whose text the disk no longer has, a tab with more than one window, and a file the user keeps. The limit gives way, not the file.
- **Kept** is what `<leader>k`, `:pin`, a double click, `:tabnew file` and the command line do already for the preview tab (0048). It now also counts for a file that is no preview.
- **When:** in Normal mode, with no command half typed and no question open. It asks nothing, because nothing in it can be lost.
- Tabs with no file, such as a plugin's or `:help`, neither count nor close.

**Why:** tabs close only as others open, so none is gone when the user comes back. VS Code limits open editors in the same way.

**Limits:** the undo history goes with the file, as when the user closes it, unless `[history.undo]` is on.

**Rejected:**
- Closing after some time without use: tabs would be gone after a break, with nothing done to cause it.
- A message for each closed file: it would cover the message of the file that opened.
