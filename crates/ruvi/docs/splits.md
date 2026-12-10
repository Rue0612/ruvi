# Splits, Tabpages, Quickfix & Diff Mode

## Windows & Splits

- `<C-w>s` / `:sp [file]` — Horizontal split (`splitbelow = true` by default)
- `<C-w>v` / `:vsp [file]` — Vertical split (`splitright = true` by default)
- `<C-w>c` / `<C-w>q` / `:close` — Close active window
- `<C-w>o` / `:only` — Close all other windows in active tabpage
- `<C-w>w` / `<C-w>W` — Cycle window focus forward / backward
- `<C-Left/Down/Up/Right>` / `<C-w>h/j/k/l` — Focus directional split
- `<C-w><`, `<C-w>>`, `<C-w>+`, `<C-w>-`, `<C-w>=` — Resize and equalize splits

## Tabpages

- `:tabnew [file]` (`:tabe`) — Open a new tabpage
- `:tabc` (`:tabclose`) — Close active tabpage
- `gt` / `:tabn` — Next tabpage
- `gT` / `:tabp` — Previous tabpage
- Mouse clicks on the tabline switch tabs directly when `mouse = true`

## Quickfix & Location Lists

- `:copen` / `:cclose` — Open / close global quickfix split
- `:cn` / `:cp` / `:cfir` / `:cla` / `:cc [n]` — Navigate quickfix entries
- `:lopen` / `:lclose`, `:lnext` / `:lprev` / `:lfirst` / `:llast` / `:ll [n]` — Window-local location list
- `<CR>` inside a `"qf"` window jumps to the entry in the origin editor window

## Diff Mode & Scrollbind

- `:diffthis` — Enable diff highlighting on active window
- `:diffoff` / `:diffoff!` — Disable diff mode on active window / tabpage
- `:diffsplit <file>` — Open vertical split and diff against active window
- `:windo diffthis` — Diff all windows in the active tabpage
- `]c` / `[c` — Jump to next / previous diff hunk
- `:set scb` / `:set noscb` / `:set scb!` — Toggle synchronized scrolling
