# 0133. A save trims the end of lines

Accepted, 2026-12-30

**Decision:** with `trim_trailing_whitespace = true` in `.editorconfig`, the user's saves take the spaces and tabs at the end of every line. The setting was read and documented, but did nothing. It follows the rules of [0112](0112-a-save-ends-the-last-line.md):
- After the save, the buffer holds the text that is on disk.
- The change joins the last undo step. Without an edit before the save it is a step of its own, so `u` can bring the blanks back.
- While there is something to redo, a save changes nothing: the edit would drop what can be redone.
- Reviews write the exact text that was accepted.
- A file that Ruvi doesn't read whole as text is never changed.

**Why:** the project's own file asks for it, and Neovim does it. There is no option in `config.toml`: only a project knows whether its files may change this way.

**Rejected:**
- Only the lines that were edited: other editors trim the whole file, and the diff would depend on who saves it.
- Other Unicode spaces and a stray carriage return: Neovim leaves them, and they may be meant.
