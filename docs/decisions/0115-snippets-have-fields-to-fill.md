# 0115. Snippets have fields to fill

Proposed, 2026-12-30

**Decision:** Ruvi tells language servers that it takes snippets, and `<Tab>` / `<S-Tab>` go through the fields of an accepted one.
- `ruvi-protocols` reads the snippet and returns plain text and the places of its fields. The snippet comes from a program Ruvi doesn't control, so its nesting, its fields and the text they repeat have limits.
- Each field is a mark of the buffer, so it follows the text through edits, undo and redo.
- A field that has text is selected in Select mode, which lives in `ruvi-modal` like the other modes. It runs inside an insert: a key that types replaces the selection and goes on in Insert mode.
- With the completion menu open, `<Tab>` accepts. Only then does it go to the next field, and with no field left it indents.
- A snippet accepted inside a field is filled first; the outer one goes on after it.
- Each field is an undo step of its own, and `.` types the last field's text again.

**Why:** servers send a function's arguments and whole blocks only to editors that take snippets. Rue's Neovim (blink.cmp `super-tab` with LuaSnip) works like this.

**Waits for Rue:** where the field's old text goes, `<BS>` on a selected field, when a snippet ends, and when a repeated field is updated.

**Limits:**
- A choice (`${1|a,b|}`) starts with its first option and shows no list. Changes to repeated text (`${1/a/b/}`) and variables without a default give nothing.
- `<C-o>` in Select mode does nothing.

**Rejected:**
- Treating Select mode as a Visual mode: every Visual command would have to be kept from the keys that type.
- Keeping the fields' places outside the buffer: each edit and each undo would have to be followed twice.
