# 0153. Names have the color the language server says

Accepted, 2027-01-01. Claude chose the details below while Rue was away. They can still change.

**Decision:**
- Ruvi asks the language server what each name on the screen is (LSP's semantic tokens) and paints it over the grammar's color. Names in the line of a closed fold keep the color they have when it is open.
- Only names count. Texts, numbers, comments, attributes and words of the language keep the grammar's colors. So does a built-in name or a constant that the server calls by a plainer word, such as `function` or `variable`.
- It uses the theme's `[syntax]` groups, with no new key. `server_colors = false` turns it off; it is on by default.
- Ruvi asks for the lines on the screen and 50 more on each side, when the text or the view changes, and not in Insert mode. A name whose letters change goes back to the grammar's color until the next answer.
- Nothing changes in what a server may do: only servers of folders you trust run, as before.

**Why:** the grammar sees one file and guesses. In `io::stdin()` it can't know that `io` is a module. Neovim colors names this way, and Rue's closed folds there do too. Colors in the folds alone would change as a fold closes.

**Limits:** a server that answers only for whole files, such as `clangd`, is asked for the whole file again when you scroll past the lines Ruvi has. Modifiers, such as `mutable` or `deprecated`, have no look.

**Rejected:**
- All the tokens over the grammar: servers say `string` or `comment` where the grammar also knows escapes and attributes (0124, 0125).
- Asking for changes only (`full/delta`): asking for the lines on the screen is already small.
- Colors while typing: names would change color at each key.
