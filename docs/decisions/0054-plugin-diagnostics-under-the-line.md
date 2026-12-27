# 0054. Plugins mark lines, and their messages go under them

Accepted, 2026-12-26. Extends [0031](./0031-review-code-and-map-views.md).

**Decision:**
- **`editor/diagnostics/set` sends the whole list of one plugin for one buffer.** It replaces the list before; an empty one clears it.
- **It needs `ui` and `editor-read`.** A plugin that can point at a line can read it.
- **`source` is the plugin's name, set by Ruvi,** so that no plugin passes for a compiler.
- **A plugin's message is drawn under its line, whole,** wrapped to the window. A language server's stays after the line.
- **The marks go when the plugin stops.**

**Why:** the harness has to show what is wrong in a plan you edit, where you fix it. Its messages are sentences, which the end of a line would cut.

**Rejected:**
- One diagnostic per call, with ids: a plugin that loses count leaves old errors on screen.
- The message after the line, as for a language server: cut at the window's edge.
- A field to choose the place: nothing asks for it yet, and it can be added.
