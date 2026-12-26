# Splits, Tabpages, Quickfix & Diff Mode

## Windows & Splits

- `<C-w>s` / `:sp [file]` — Horizontal split (`splitbelow`)
- `<C-w>v` / `:vs [file]` — Vertical split (`splitright`)
- `<C-w>c` / `<C-w>q` / `:close` — Close the window
- `<C-w>o` / `:only` — Close the others in this tab
- `<C-w>w` / `<C-w>W` — Next / previous window
- `<C-Left/Down/Up/Right>` / `<C-w>h/j/k/l` — Window on that side
- `<C-w><`, `<C-w>>`, `<C-w>+`, `<C-w>-`, `<C-w>=` — Resize, or make them equal

## Where New Windows Open (`window-placement`)

New windows open in a new tab after the current one: `:help`, lists and splits. `:diffsplit` still splits. `[windows]` changes it, for all (`open`) or per kind (`help`, `lists`, `split`, `diff`), with `"tab"` or `"split"`:

```toml
[windows]
open = "split"   # Vim behavior for everything
lists = "tab"    # except quickfix and LSP lists
```

`<CR>` in a list goes back to the window it came from. An open help window is reused.

## Switching Windows (`window-switch`)

`<S-Tab>` in Normal mode works like Alt+Tab, across tabs. One press goes to the last window you used. Quick presses, within 0.6 seconds, go further back. The action is `window.switch_recent`.

## Tabpages

- `:tabnew [file]` (`:tabe`) — New tab
- `:tabc` (`:tabclose`) — Close the tab
- `gt` / `:tabn` — Next tab
- `gT` / `:tabp` — Previous tab

With `mouse = true`, click a tab to open it, or the `X` in the last column to close the current one. The tab under the mouse shows a close icon (`tab_close_button`). Closing a tab keeps its buffers.

` 2+ main.rs ` means two windows (`2`), unsaved changes (`+`) and the file name. Files with the same name also show the folders that tell them apart: `core/lib.rs`, `tui/lib.rs`. Plugin tabs show the plugin's title. A `┃` mark starts each tab: blue on the current one, gray on the others. When the tabs don't fit, the bar shows the group with the current tab, and `‹3` and `5›` count the hidden ones on each side: click a count to go there. `showtabline`: `0` never, `1` with two or more tabs (default), `2` always. Theme keys: `tabline_fg`, `tabline_bg`, `tabline_active_fg`, `tabline_active_bg`, `tabline_indicator_fg`, `tabline_inactive_indicator_fg`, `tabline_fill_bg`, `tabline_count_fg`, `tabline_hidden_fg`, `tabline_hover_bg`, `tabline_close_fg`.

## Quickfix & Location Lists

- `:copen` / `:cclose` — Open / close the quickfix list
- `:cn` / `:cp` / `:cfir` / `:cla` / `:cc [n]` — Next, previous, first, last, entry `n`
- `:lopen` / `:lclose`, `:lnext` / `:lprev` / `:lfirst` / `:llast` / `:ll [n]` — The same for the window's location list
- `<CR>` — Go to the entry under the cursor

## Diff Mode & Scrollbind

- `:diffthis` — Compare this window
- `:diffoff` / `:diffoff!` — Stop, in this window / in the tab
- `:diffsplit <file>` — Compare with a file in a split
- `:windo diffthis` — Compare every window in the tab
- `]c` / `[c` — Next / previous change
- `:set scb` / `:set noscb` / `:set scb!` — Scroll windows together
