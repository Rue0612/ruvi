# 0124. The last pattern colors a word

Accepted, 2026-12-30.

**Decision:** when several patterns of a grammar's `highlights.scm` match the same piece of code, the last one gives the color.
- **The smaller piece still wins over the larger one around it**, also when the window shows only a part of both.
- **A pattern's `#set! priority` comes first.** Without one it is 100.
- **Captures that aren't colors are skipped:** helpers (`@_name`) and marks for a spell checker (`@spell`).
- **An inherited query comes before the grammar's own,** so the own patterns win, as before.
- **Ruvi adds a few patterns of its own** after a grammar's, in `treesitter/additions/`, where the grammar's query gives a wrong color even with this rule: CSS, Go, JSON, Python and Rust. They belong to one repository: a grammar from another place never gets them. If they don't fit a version of the grammar, Ruvi leaves them out and says so in the log.

**Why:** Tree-sitter's own highlighter and Neovim both work this way, and grammars are written for them, with the general pattern first. Ruvi kept the first one, so a called method had the color of a property, and Python's and JavaScript's functions the color of a variable.

Go's and JSON's queries are still in the opposite order, which Tree-sitter once used, also in their newest versions. Under the new rule they would lose their colors, so Ruvi repeats the patterns that matter.

**Limits:**
- Ruvi doesn't follow local names, so a parameter called `module` in JavaScript has the color of the built-in one.
- A grammar installed by hand whose query was written for the old order gets other colors, until its order is changed.

**Rejected:**
- Keep the first pattern and turn the order of each query around: a list of exceptions that grows with every language.
- Say in the catalog which order each query uses: CSS mixes both, and Python's method calls are wrong in both.
- Neovim's own queries for every language: they follow newer grammars than the catalog's, and every color would change at once. Worth another look when the catalog is updated.
