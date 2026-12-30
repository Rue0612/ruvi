# 0134. Reading a file again can be undone

Accepted, 2026-12-30

**Decision:** when Ruvi reads an open file again (`autoread`, `:e`, `:e!`), the new text comes in as one change, made of the lines that differ.
- `u` brings back the text from before, unsaved changes included, and the older history stays. The file then counts as changed, because the disk has another text.
- Marks, breakpoints, folds and the cursor of every window stay on their text. Where a whole block was rewritten, they keep their line in it.
- A file that Ruvi doesn't read whole as text, before or after, is replaced whole and has no history.
- A plugin's review that was followed through undo (0050) stops being followed, as before: what counts is what the disk has.

The cursors of the other windows also follow every other change of the text, and their view doesn't scroll. So do the places kept by line: `<C-o>`, `g;`, `'A`, `gi` and the lists of errors, as in Vim.

**Why:** formatting with `:w | !cargo fmt`, a `git checkout` or an agent's edit threw away the whole undo history and the marks, and left the cursor on other text. Neovim keeps the undo (`undoreload`).

**Rejected:**
- Undo with the whole old text, as Neovim does: every mark is lost, and the language server and the syntax start again.
- A limit on the size, as `undoreload` has: the comparison already has a time limit (0077), and only the lines that differ are kept.
