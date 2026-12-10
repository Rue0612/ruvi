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
