# 0148. One language inside another

Accepted, 2027-01-01.

**Decision:** a part of a file in another language is colored by that language's grammar, as the `injections.scm` of the file's grammar says: links, bold text and code blocks in Markdown, scripts and styles in HTML.
- **Only the rows on screen.** The inner trees are made while coloring those rows, kept while the text around them changes, and parsed again only where an edit touched them.
- **The inner color wins** over the one around it, and its plain text is plain. What belongs to the outer language, such as the `>` of each line of a quote, keeps its own color and is left out of the inner text.
- **A language is found by its grammar's name or a file extension** (`rust`, `rs`), plus two names that are neither: `shell` and `golang`. The name in the file is only compared with the installed grammars; it is never a path or a command.
- **Coloring never installs or compiles a grammar.** A language that isn't ready stays without colors.
- **At most three languages deep.**
- **A grammar's pattern for its own language is ignored.** Rust's reads the inside of each macro as Rust again, but the grammar already colors it, and a part of a macro is rarely whole code.
- **Ruvi adds the cells of Markdown tables,** which the grammar leaves out, in `treesitter/additions/`.

**Frames:** coloring still holds up a frame for 4 ms. Rows it doesn't get to are colored in the next frames, which Ruvi now asks for by itself. Before, they stayed plain until the next key. Found rows are kept until the text changes, so each frame goes on where the last one stopped. A row that no frame finishes gets up to 16 ms, and after four tries it keeps the colors found so far.

**Security:** a little looser. Opening a file may now run the parsers of other installed languages on its text, not only its own. A parser is C code inside Ruvi, so a hostile Markdown file reaches as many of them as it names. They are the same pinned parsers that opening a file of their language runs. Turn one off with `treesitter.disabled`.

**Limits:**
- Parts that a grammar wants read together as one text (`injection.combined`), such as the pieces of a JavaScript template, are read one by one.
- Folds and indentation follow the file's own language.

**Rejected:**
- Parse every inner part of the file when it opens: a long Markdown file has thousands of them.
- Neovim's own `injections.scm`: written for newer grammars than the catalog's, as its highlights are (decision 0124).
