# Splits, Tabpages, Quickfix & Diff Mode

## Windows & Splits

- `<C-w>s` / `:sp [file]` — Horizontal split (`splitbelow = true` by default)
- `<C-w>v` / `:vsp [file]` — Vertical split (`splitright = true` by default)
- `<C-w>c` / `<C-w>q` / `:close` — Close active window
- `<C-w>o` / `:only` — Close all other windows in active tabpage
- `<C-w>w` / `<C-w>W` — Cycle window focus forward / backward
- `<C-Left/Down/Up/Right>` / `<C-w>h/j/k/l` — Focus directional split
- `<C-w><`, `<C-w>>`, `<C-w>+`, `<C-w>-`, `<C-w>=` — Resize and equalize splits

## Where New Windows Open (`window-placement`)

Ruvi keeps one window on screen by default: every new window opens in a new
tab right after the current one, instead of splitting the screen. This covers
`:help`, quickfix and location lists (`:copen`, `:lopen`, LSP references,
`<leader>q` diagnostics) and `:split` / `:vsplit` / `<C-w>s` / `<C-w>v`.
`:diffsplit` still splits, because a diff needs both sides visible. Floating
windows and plugin panels are drawn over the editor and are not affected.

`[windows]` in `config.toml` changes this, for every kind with `open` or per
kind with `help`, `lists`, `split` and `diff`. Each takes `"tab"` or
`"split"` (`:help windows.open`):

```toml
[windows]
open = "split"   # Vim behavior for everything
lists = "tab"    # except quickfix and LSP lists
```

With lists in tabs, pressing `<CR>` on an entry jumps back to the window the
list was opened from, in its own tab, and `:cclose` closes the list's tab.
An open help window is reused from any tab.

## Switching Windows (`window-switch`)

`<S-Tab>` in Normal mode works like Alt+Tab: it focuses the window you used
before the current one, in whatever tab or split it is. Press it again after a
short pause to come back. Press it several times quickly (each press within
0.6 seconds of the last) to go further back through the windows you used, most
recent first; when you stop, the window you landed on becomes the most recent
one and the window you left is next in line. Closed windows are skipped.

Insert-mode `<S-Tab>` and command-line completion `<S-Tab>` are not affected.
The action is `window.switch_recent`; bind it to another key or disable
`<S-Tab>` in `[keymaps]` (`:help config`).

## Tabpages

- `:tabnew [file]` (`:tabe`) — Open a new tabpage
- `:tabc` (`:tabclose`) — Close active tabpage
- `gt` / `:tabn` — Next tabpage
- `gT` / `:tabp` — Previous tabpage
- Mouse clicks on the tabline switch tabs directly when `mouse = true`; the `X` in the
  last column closes the current tabpage. A tab under the mouse turns lighter and shows a
  close icon after its label; a click on the icon closes that tab (its buffers stay
  loaded). `tab_close_button`, `tab_close_icon` and `tab_close_padding` in `config.toml`
  choose which tabs show it, the icon and the space before it
- The tabline lays tabs out like Neovim's built-in one: ` 2+ c/r/s/main.rs ` shows the
  window count (when above 1), `+` for unsaved changes and the file path with folders
  shortened to one letter. A plugin tab shows the title the plugin gave it (`Chat demo-1`,
  `Review demo-1`). Each tab has its own background and
  every tab starts with a `▎` mark: gray on the other tabs, blue on the current tab,
  which is also lighter with a bold label.
  `showtabline` in `config.toml`: `0` never, `1` only with 2+ tabs (default), `2` always.
  Theme keys: `tabline_fg`, `tabline_bg` (other tabs), `tabline_active_fg`,
  `tabline_active_bg` (current tab), `tabline_indicator_fg` (the current tab's `▎`
  mark), `tabline_inactive_indicator_fg` (the other tabs' mark), `tabline_fill_bg`
  (the rest of the row), `tabline_count_fg`, `tabline_hover_bg` (tab under the mouse),
  `tabline_close_fg` (close icon).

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
