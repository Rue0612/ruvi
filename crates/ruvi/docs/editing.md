# Editing, Visual Mode, Registers & Undo

## Insert & Normal Edits

- `i` / `a` / `I` / `A` / `o` / `O` — Enter Insert mode (`<Esc>` or `<C-[>` returns to Normal)
- `x` / `X` — Delete grapheme cluster under / before cursor
- `r{char}` — Replace character under cursor
- `s` / `S` — Substitute character(s) / line(s)
- `J` / `gJ` — Join lines (with or without space normalization)
- `~` — Toggle case of grapheme under cursor
- `.` — Repeat last repeatable change (with optional count override)

## Operators & Composable Grammar

Grammar: `[count]["reg]<operator>[count]<motion|text-object>`

- `d` — Delete (`dd` linewise)
- `c` — Change (`cc` linewise)
- `y` — Yank (`yy` linewise)
- `>` / `<` — Indent / dedent (`>>`, `<<`)

## Visual Mode

- `v` — Character-wise Visual (`VISUAL`)
- `V` — Line-wise Visual (`V-LINE`)
- `<C-v>` — Block-wise Visual (`V-BLOCK`, supports `I`/`A` multi-row block insert)
- `o` / `O` — Swap Visual anchor and cursor
- `gv` — Reselect previous Visual selection

## Registers, Clipboard & Macros

- `"a`..`"z` — Named registers (`"A`..`"Z` append)
- `""`, `"0`, `"1`..`"9`, `"+`, `"*`, `"_`, `"/`, `":`, `".`, `"%` — Special registers
- `clipboard = "unnamedplus"` (default) syncs unnamed register with the OS clipboard
- `q{reg}` — Record macro (`q` stops recording); `@{reg}` / `@@` replays macro

## Undo & Redo

- `u` — Undo transaction (tree/stack entries restore cursor & extmarks)
- `<C-r>` — Redo transaction
- `:%s/.../.../g` commits a single atomic transaction so one `u` reverts all replacements

## Surround (`[surround] enabled = true`, the default)

Like mini.surround in Rue's Neovim. `s` alone still substitutes (after
`timeoutlen`, or when the next key is not `a`, `d` or `r`).

- `sa{motion}{char}` — add a surrounding around the motion or text object
  (`saiw)` gives `(word)`); Visual `sa{char}` surrounds the selection. A
  count before `sa` repeats it (`2saiw)` gives `((word))`).
- `sd{char}` — delete the surrounding around the cursor (`sd)`, `sd"`, `sdf`
  for a function call, `sdt` for a tag); `sdn{char}` / `sdl{char}` delete the
  next / previous one.
- `sr{old}{new}` — replace a surrounding (`sr)]`); `srn` / `srl` work on the
  next / previous one.
- Chars: `(` `[` `{` `<` add inner spaces (`( word )`) and remove them in
  `sd` / `sr`; `)` `]` `}` `>` and `b` do not. `q` is a quote (`"` when adding,
  any of `'` `"` `` ` `` when searching). Any other char surrounds with itself.
- `.` repeats `sa`, `sd` and `sr`.
- Adding a function call (`f`), tag (`t`) or custom text (`?`) asks for text in
  mini.surround; Ruvi does not ask yet, so these do nothing when adding.

```toml
[surround]
enabled = true
n_lines = 20  # lines searched by sd / sr
```

