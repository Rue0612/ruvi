# 0011. The Vim grammar is one input layer

Accepted, 2026-12-13

**Decision:** `ruvi-modal` turns keys into editor actions. Actions, the code that applies them and the mouse don't assume Vim modes. New code outside `ruvi-modal` adds no such assumption.

**Why:** a standard, non-modal mode can come later as a second input layer, not a second editor.

**To revisit when that mode is built:** the neutral part of `Action`, actions tied to modes (`EnterInsert`, `EnterVisual`), and `KeyPress`, `KeyCode` and `KeyModifiers` may move to shared code.

**Rejected:**
- A standard mode made of remapped Vim keys: it would still be modal underneath.
- No rule for now: Vim-only paths would spread.
