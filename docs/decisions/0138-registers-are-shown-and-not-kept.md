# 0138. Registers are shown, and not kept

Accepted, 2026-12-31.

**Decision:**
- `:reg` shows the registers in the box of a long message, as `:ls` does, and `:messages` doesn't keep it.
- `:earlier` and `:later` count the times and the saves of the text in memory only.

**Why:** a register can hold a password, and so can the clipboard. A plugin with `editor-read` reads the open text, so a tab like that of `:messages` would hand it over. The times say when the user worked, and what Ruvi keeps about that is off unless they turn it on ([0049](./0049-histories-are-opt-in.md)).

**Rejected:**
- A read-only tab, as `:messages` has: see above.
- Times in the undo file: they would only help `:earlier 10m` across sessions.
- Branches of undo, as Neovim has: a change after an undo drops what was undone, as before. It would be a change of its own.
