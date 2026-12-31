# 0146. Undone text stays until the file closes

Accepted, 2026-12-31. Rue chose memory only.

**Decision:**
- **A change made after an undo keeps the undone ones.** `u` and `<C-r>` work as before; `g-`, `g+`, `:undo N`, `:earlier` and `:later` go through every text the file had, in the order the changes were made, as in Neovim.
- **In memory only.** They are gone when the file closes. `[history.undo]` saves what `u` and `<C-r>` reach, as it did: the undo file has the same format.
- **How:** next to the undo and redo stacks there is a list of branches. When a change comes, the redo stack becomes a branch that remembers the change it starts after. Going to a text undoes to where its branch starts, and that branch becomes the redo stack.
- **`:earlier 1f` finds the first text again** when the file was saved before any change. Neovim 0.13 stays where it is.
- **Plugins are told as before:** `review/undone` also comes when accepted code returns this way.

**Why:** one key typed after `u` lost everything undone.

**Rejected:**
- Saving them too: a record of text the user gave up on, and a new format of the undo file. It can come later.
- One tree instead of the stacks: `u`, `<C-r>`, the undo file and the reviews of plugins all use the stacks, which hold the same.
