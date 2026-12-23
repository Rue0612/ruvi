# 0004. New windows open in tabs, and Shift+Tab switches between them

Accepted, 2026-12-12

**Decision:**
- Every new window opens in a tab after the current one: `:help`, lists and splits. `:diffsplit` still splits. Floats and plugin panels stay on top.
- `[windows]` changes it for all windows (`open`) or per kind (`help`, `lists`, `split`, `diff`).
- `<S-Tab>` in Normal mode switches like Alt+Tab, most recent window first, across tabs.
- Later, a `"terminal"` mode will open a window in another terminal as a client of the same session. It needs its own decision first.

**Why:** one window on screen keeps the focus. One session owns buffers and undo, so agents, plugins and the user never overwrite each other.

**Rejected:**
- Vim splits by default: they clutter the screen.
- `<S-Tab>` in tab order: more presses to reach the last window.
- A separate Ruvi per terminal: two unsaved copies of a file can overwrite each other.
