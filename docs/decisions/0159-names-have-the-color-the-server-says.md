# 0159. Names have the color the language server says

Proposed, 2027-01-01. Waits for Rue to see the pictures: it changes the colors of open code too, and [0125](./0125-enum-variants-and-derive-have-colors.md) had rejected asking the server.

**Decision:**
- Ruvi asks the language server what each name on the screen is (LSP's semantic tokens) and paints it over the grammar's color. Names in the line of a closed fold keep the color they have when it is open.
- It uses the theme's `[syntax]` groups, with no new key. `server_colors = false` turns it off; it is on by default.
- The grammar's color stays where 0124 and 0125 chose it:
  - texts, numbers, comments and words of the language;
  - attributes, `derive` and the traits it names;
  - built-in names and constants that the server calls by a plainer word, such as `function` or `variable`;
  - what looks like a constructor, unless the server says that it is a variant.
- Ruvi asks for the lines on the screen and 50 more on each side, when the text or the view changes, and not in Insert mode. A name whose letters change goes back to the grammar's color until the next answer.
- Nothing changes in what a server may do: only servers of folders you trust run, as before.

**What looks different from the grammar alone:**
- A parameter or a variable that is called (`check(limit)`) no longer looks like a function.
- Modules and parameters have their color everywhere, not only where they are declared.
- The limits that 0125 lists for variants go away: `Kind::IO`, an associated constant of one letter, `Outer::Inner`, and a variant brought in with `use`.

**Why:** the grammar sees one file and guesses. Neovim colors names this way, and Rue's closed folds there do too. Colors in the folds alone would change as a fold closes. 0125 rejected the server because its colors come late. They still do, but the grammar's show at once, and only the names it got wrong change.

**Limits:** a server that answers only for whole files, such as `clangd`, is asked for the whole file again when you scroll past the lines Ruvi has. Modifiers, such as `mutable` or `deprecated`, have no look.

**Rejected:**
- All the tokens over the grammar: servers say `string` or `comment` where the grammar also knows escapes and attributes.
- Asking for changes only (`full/delta`): asking for the lines on the screen is already small.
- Colors while typing: names would change color at each key.
