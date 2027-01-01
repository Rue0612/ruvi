# Motions, Navigation & Text Objects

A motion takes a count: `[count]<motion>`. A text object follows an operator: `<op>[count]{i|a}<object>`.

## Lines

- `h` / `j` / `k` / `l` — Left, down, up, right (arrows too)
- `0` / `<Home>` — Start of the line
- `^` — First non-blank character
- `$` / `<End>` — End of the line
- `g_` — Last non-blank character
- `{count}|` — Screen column
- `+` / `<CR>` / `-` / `_` — First non-blank of the next, next, previous, current line
- `gj` / `gk` / `g0` / `g^` / `g$` — The same on wrapped screen lines

## Words, paragraphs and brackets

- `w` / `b` / `e` / `ge` — Next word, previous word, end, previous end
- `W` / `B` / `E` / `gE` — The same for words separated by spaces
- `f{c}` / `F{c}` / `t{c}` / `T{c}` — To or before a character on the line (`;` repeats, `,` reverses)
- `{` / `}` — Previous / next paragraph
- `(` / `)` — Previous / next sentence
- `%` — Matching bracket; `{count}%` goes to that percentage of the file
- `gg` / `G` — First / last line, or line `[count]`. The line break at the end of a file starts no line, as in Vim
- `H` / `M` / `L` — Top, middle, bottom of the window

## Marks and jumps

- `m{a-z}` — Set a mark in the buffer; `m{A-Z}` sets a global one
- `'{mark}` / `` `{mark} `` — Go to the line / exact place of a mark
- `:marks [names]` — Show the marks with their line, column (from 0) and text, or their file: all, or the named ones (`:marks aB`)
- `<C-o>` / `<C-i>` — Older / newer jump. A line is in the list once
- `:jumps` — Show the list. The number is how many `<C-o>` go to a place above the `>`, or `<C-i>` to one below it
- `g;` / `g,` — Older / newer change
- `gf` — Open the file whose name is under the cursor, or the next one on the line. Ruvi looks beside the open file, then in the working directory; `~/` works. `<C-o>` comes back
- `gF` — The same, at the line after the name (`src/main.rs:12`)
- `gx` — Open the web page whose address is under the cursor, or the next one on the line, in your browser. Ruvi shows the site and the whole address first, and opens it when you say yes, or copies the address. Only `https://` pages of a site with a plain name (`:help browser`)
- `<C-g>` — Show the file's name, its lines and how far down you are. `1<C-g>` shows the full path, `2<C-g>` the buffer's number too
- `ga` — Show the codes of the character under the cursor: decimal, hexadecimal and octal

`:messages` doesn't keep `:marks` and `:jumps`: they quote your text.

These places stay on their line when lines come or go above it.

## Text objects

`i` is inner, `a` is around.

- `gn` / `gN` — The next / previous search match (`cgn`, then `.` changes the one after). In Normal mode it selects the match
- `iw` / `aw`, `iW` / `aW` — Word
- `ip` / `ap`, `is` / `as` — Paragraph, sentence
- `i(` / `a(` (`ib`/`ab`), `i[` / `a[`, `i{` / `a{` (`iB`/`aB`), `i<` / `a<` — Brackets
- `i"` / `a"`, `i'` / `a'`, `` i` `` / `` a` `` — Quotes

A count takes more words, sentences or paragraphs (`d2aw`). In Visual mode, so does typing the object again (`vapap`), backwards when the cursor is at the start of the selection (`o`).

## mini.ai Text Objects (`[textobjects] ai = true`, the default)

They work like mini.ai: the cursor line first, then `n_lines` around it. The smallest object around the cursor wins, or else the next one. A count picks an outer object (`d2i)`). In Visual mode, repeating `i)` / `a)` grows the selection.

- `(` `[` `{` `<` — Brackets without the inner spaces; `)` `]` `}` `>` keep them
- `b` — Any of `()`, `[]`, `{}`; `q` — any of `''`, `""`, ` `` `
- `"` `'` `` ` `` — Quotes, paired from the start of the line
- `a` — Function argument; `aa` takes one comma too
- `f` — Function call: `af` is `foo.bar(1, 2)`, `if` is `1, 2`
- `t` — HTML/XML tag
- Any other punctuation (`_`, `,`, `*`, `/`, ...) — Text between two of them; `a` takes the right one too
- `an{obj}` / `in{obj}` — Next object; `al{obj}` / `il{obj}` — previous object
- `g[{obj}` / `g]{obj}` — Left / right edge of `a{obj}`
- `w`, `W`, `s`, `p`, `B` and other letters — Vim's objects

```toml
[textobjects]
ai = true      # false: plain Vim text objects
n_lines = 500  # lines searched around the cursor
```
