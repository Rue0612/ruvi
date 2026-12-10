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
