# 0070. Files that Ruvi opens for a plugin stay in its folders

Accepted, 2026-12-27. Extends 0065 from the sandbox to `editor/open`, `tab/open` and reviews.

**Decision:**
- **Resolved once:** the project when Ruvi opens it, a plugin's data directory when it is registered, a tab's folder at `tab/open`. Each call is compared with that real path, never with what the folder's name leads to now.
- **No hints:** a path outside gets the same answer whether something is there or not, and the answer never says where a link leads. A `..` counts only in a folder the plugin reaches: from outside, where it ends up tells what is there.
- **Its own tabs only:** a plugin reaches the folders of the tabs it opened, not those of other plugins.
- **No links between check and use:** the resolved path is opened name by name without following links. A review and a save write through the open folder, so replacing the folder meanwhile changes nothing.
- **An open file stays that file:** a buffer remembers its real path. When a link leads its path elsewhere, `autoread` keeps the text and says where, and `:w` needs `!`. `:e!` reads the other file.
- **What a process has open is read, not saved to:** only the system can follow `/proc/<pid>/root`, `cwd` or `fd/<n>`, and the text of such a link can name another file. `:w` there asks for the file's own path.

**Why:** Ruvi runs outside the sandbox, so what it opens for a plugin needs the same rule as what the plugin opens itself.

**Rejected:**
- Comparing paths again right before the use: leaves the time between the two.
- Refusing every link: users keep their own files behind links, and those work as before.
