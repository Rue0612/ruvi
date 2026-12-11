# Motions, Navigation & Text Objects

Ruvi implements Vim-compatible composable motions (`[count]<motion>`) and text objects (`<op>[count]{i|a}<object>`).

## Basic & Line Motions

- `h` / `j` / `k` / `l` (and arrow keys) — Move left, down, up, right
- `0` / `<Home>` — Column `0` of logical line
- `^` — First non-blank character on current line
- `$` / `<End>` — End of current (or `count`-th) line
- `g_` — Last non-blank character on current line
- `{count}|` — Jump to 1-based screen display column
- `+` / `<CR>` / `-` / `_` — Linewise first non-blank navigation
- `gj` / `gk` / `g0` / `g^` / `g$` — Visual (wrapped) display-line motions

## Word, Paragraph & Bracket Motions

- `w` / `b` / `e` / `ge` — Keyword word forward, backward, end, previous end
- `W` / `B` / `E` / `gE` — Whitespace-delimited WORD motions
- `f{c}` / `F{c}` / `t{c}` / `T{c}` — Single-line character search (`;` repeats, `,` reverses)
- `{` / `}` — Paragraph backward / forward
- `(` / `)` — Sentence backward / forward
- `%` — Jump to matching bracket (`()`, `[]`, `{}`), or `{count}%` file percentage
- `gg` / `G` — Buffer start/end (or `[count]gg` / `[count]G` to 1-based line)
- `H` / `M` / `L` — Top, middle, bottom line of active window

## Marks, Jumps & Changelist

- `m{a-z}` — Set buffer-local mark; `m{A-Z}` — Set global mark
- `'{mark}` / `` `{mark} `` — Jump to mark (linewise vs exact column)
- `<C-o>` / `<C-i>` — Step backward / forward in jump list
- `g;` / `g,` — Step older / newer in change list

## Text Objects (Operator-Pending & Visual)

- `iw` / `aw`, `iW` / `aW` — Inner / around word or WORD
- `ip` / `ap`, `is` / `as` — Inner / around paragraph or sentence
- `i(` / `a(` (`ib`/`ab`), `i[` / `a[`, `i{` / `a{` (`iB`/`aB`), `i<` / `a<` — Delimiter blocks
- `i"` / `a"`, `i'` / `a'`, `` i` `` / `` a` `` — Quoted strings

## mini.ai Text Objects (`[textobjects] ai = true`, the default)

With `ai` on, `a` / `i` objects work like mini.ai in Rue's Neovim: they
search the cursor line first, then `n_lines` lines around it, and pick the
smallest object around the cursor, or else the next one to the right. So
`di(` on `x (ab) (cd)` with the cursor on `x` empties `(ab)`, and `ci"` works
anywhere before the string. A count picks an outer object (`d2i)`), and in
Visual mode repeating `i)` / `a)` grows the selection.

- `(` `[` `{` `<` — inner drops the whitespace next to the brackets; `)` `]` `}` `>` keep it
- `b` — any of `()`, `[]`, `{}`; `q` — any of `''`, `""`, ` `` `
- `"` `'` `` ` `` — quotes, paired from the line start (`"a" x "b"`: never ` x `)
- `a` — function argument: `aa` takes one comma with it, `ia` only the argument
- `f` — function call: `af` is `foo.bar(1, 2)`, `if` is `1, 2`
- `t` — HTML/XML tag: `it` is the content, `at` the whole tag
- Any other punctuation (`_`, `,`, `*`, `/`, ...) — the text between two of
  them; `a` also takes the right one (`da_` on `x_ab_c` gives `x_c`)
- `an{obj}` / `in{obj}` — next object; `al{obj}` / `il{obj}` — last (previous) object
- `g[{obj}` / `g]{obj}` — jump to the left / right edge of `a{obj}` (also after an operator)
- `w`, `W`, `s`, `p`, `B` and other letters keep Vim's objects

```toml
[textobjects]
ai = true      # false: plain Vim text objects
n_lines = 500  # lines searched around the cursor
```

