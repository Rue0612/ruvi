# 0103. A search can show the text of the selected file

Accepted, 2026-12-29.

**Decision:**
- `picker_layout` says where a search shows the text of the selected file: `"palette"` (default) nowhere, `"side"` at the right, `"stacked"` under the list. Where the screen has no room, `"side"` becomes `"stacked"`, and that the palette. Keys, commands and what waits in chats have no text and stay a palette.
- One part, `features/file_preview.rs`, reads and draws the text for every list.
- Selecting a file is not opening it. The preview reads through `ruvi_core::sandbox::read_inside`: only a plain file, inside the list's folder after its links are followed, of up to 1 MiB. A path whose links change meanwhile is not followed, and a pipe or a device is never opened. A file that isn't UTF-8 or holds a zero byte is not shown, and hidden characters show their code.
- Nothing starts because of it: no buffer, no language server, no event for plugins, no setting from the file, no compiler. Colors come from grammars that are already compiled, with a time limit.
- An open file shows the editor's text, which may not be saved.
- A thread of its own reads, and only the file asked for last. A new one stops the old one between two pieces of 64 KiB. After 2 seconds the area says that the file takes too long.

**Why:** moving through a list must not wait for the disk, and a project can come from anybody.

**Limits:**
- A read that the system holds, such as on a network folder that is gone, can't be stopped. The next previews say that they are late until it ends. Keys and leaving Ruvi don't wait.
- There is no list of secret files. What a list shows can be previewed: recent files, open tabs and Ruvi's config folder too. The file and text searches leave out dotfiles and what Git ignores.
- The grammars are native code, and read a file that was only selected. They are the ones that would read it when opened.

**Rejected:**
- Opening the file in a hidden buffer: it would start language servers, tell plugins, and read the file on the main thread.
- A new thread for each read that hangs: they stay behind (decision 0075).
- The first part of a larger file: a line found by a search could be missing.
