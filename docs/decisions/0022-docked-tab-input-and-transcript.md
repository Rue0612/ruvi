# 0022. Docked tab input and plugin transcript buffers

Accepted, 2026-12-16

**Decision:**
- `tab/open` with `transcript: true` opens a read-only buffer owned by the plugin. With only `ui`, the plugin can stream into that buffer and no other. It goes away with the tab.
- `ui/input/open` docks a text box at the bottom of that tab, one per tab. It edits like the command line, wraps and grows up to a limit, then scrolls.
- `<CR>` sends the text and keeps the box, `<C-j>` adds a line, `<Up>` and `<Down>` recall, `<Esc>` goes to the transcript, and `i`, `a` or `<CR>` come back.

**Why:** any plugin can build a chat with it, the transcript has real Vim motions, and the plugin can't write to the user's buffers.

**Rejected:**
- A chat view in the core: only for one plugin.
- A side panel: windows open in tabs (0004).
- Sending with an Ex command, or filling the command line: `:` for every message.
- Giving the harness `editor-write`: too broad.
