# 0120. A list shows more about its chosen line

Accepted, 2026-12-30. Adds to [0099](./0099-one-look-for-every-box.md).

**Decision:** a view that is a list may have `details`: for a line, more lines that show under the list while the cursor is on it.
- **The plugin sends all of them with the view.** Ruvi changes them as the cursor moves, without asking the plugin.
- **Nothing moves with the cursor:** the longest detail sets the room, and a long list keeps half of the window. A longer text ends in `…`.
- **They are only read:** the cursor stays in the list, and a click there does nothing.

**Why:** the harness lists the notes that a project keeps by title, and Rue chose the drawing where the note's text shows below. Until now a plugin could only show it after a key.

**Rejected:**
- Telling the plugin where the cursor is: each step would wait for its answer, and the plugin would learn what the user looks at without a key being pressed.
- A key that opens the text: one more press for each note.
