# Windows, Tabpages, Quickfix & Diff Mode

## Windows

The terminal never splits the screen. Only `:diffsplit` and a review of an agent's change show two files side by side, and these keys work on them.

- `<C-w>c` / `<C-w>q` / `:close` — Close the window, and the file if nothing else shows it
- `<C-w>o` / `:only` — Close the others in this tab; stops if that would lose unsaved changes
- `<C-w>w` / `<C-w>W` — Next / previous window
- `<C-Left/Down/Up/Right>` / `<C-w>h/j/k/l` — Window on that side
- `<C-w><`, `<C-w>>`, `<C-w>+`, `<C-w>-`, `<C-w>=` — Resize, or make them equal

## Where New Windows Open (`window-placement`)

`:help` opens in a new tab after the current one. A quickfix or location list opens in a panel under the code: its title and counts, one row for each entry, and its keys. `<CR>` goes to the entry, `j` and `k` move, `<Esc>` closes it. `:sp file` and `:vs file` go to the file's tab, and with no file `:sp`, `:vs`, `<C-w>s` and `<C-w>v` only say that the file is already open.

`[windows]` sets this for all windows (`open`) or per kind (`help`, `lists`, `split`). `"tab"` is their only value in the terminal, except `lists`, which is `"panel"` unless set to `"tab"`. `diff` is `"split"`, side by side, unless set to `"tab"`.

`<CR>` in a list goes back to the window it came from. An open help window is reused.

## Switching Windows (`window-switch`)

`<S-Tab>` in Normal mode works like Alt+Tab, across tabs. One press goes to the last window you used. Quick presses, within 0.6 seconds, go further back. The action is `window.switch_recent`.

## Open Files (`open-files`)

Every open file has a tab, and no file stays open out of sight.

- Opening a file that is already open goes to its tab, whoever opens it: `:e`, the file tree, a search, a language server or a plugin
- Closing the last window of a file closes the file. With unsaved changes, Ruvi asks first: save, close without saving, or cancel
- Files changed in the background, such as by a rename, get tabs at the end of the bar, unsaved. You stay where you are, and `:wa` saves them all

## Closing Old Files (`close-old-files`)

With `max_file_tabs = 10` in `config.toml`, opening an eleventh file closes the one you used longest ago. `0`, the default, closes none. It happens in Normal mode, never while a command is half typed or a question is open.

These stay open, even if more than the limit are left:

- The current tab, and a tab that shows two files side by side
- A file with unsaved changes, or whose text on disk changed or is gone
- A file you keep with `<leader>k`, `:pin`, a double click on its tab or `:tabnew`, or that you named on the command line

Tabs without a file, such as a plugin's, don't count. A file closes as with `:tabc`: `u` no longer goes back after you open it again, unless `[history.undo]` is on (`:help persistence`).

## Preview Tab (`preview-tab`)

A file you only look at shares one tab: the next file you open takes it over, and the one there closes. Its mark is dotted (`┋`) and its name italic.

When a file enters it, the tab types the word `preview` next to the mark, and erases it after 2 seconds (`tab_preview_hold`, in milliseconds). Any key skips it, and the mouse over the tab shows it again. With `tab_preview_animation = false` in `config.toml` the word stays.

A file keeps its tab once you edit it or pin it with `<leader>k`, `:pin` or a double click on the tab. Files named on the command line or with `:tabnew` keep theirs from the start. It then also stays when old files close (`:help close-old-files`). The action is `tab.pin`.

## Tabpages

- `:tabnew [file]` (`:tabe`) — New tab, or the tab the file already has
- `:tabc` (`:tabclose`) — Close the tab and its files
- `:pin` — Keep this tab: it is no preview, and it stays when old files close (`:help preview-tab`)
- `gt` / `:tabn` / `:bn` — Next tab; `3gt` goes to the third tab
- `gT` / `:tabp` / `:bp` — Previous tab; `3gT` goes three back

With `mouse = true`, click a tab to open it. The tab under the mouse shows a close icon (`tab_close_button`), and clicking it closes that tab. Closing a tab closes its files (`:help open-files`).

The current tab stands apart: a thin stripe, a gap and a block in one color. The tab under the mouse has the same shape in its own color. Terminals don't say when the pointer leaves their window, so the color then stays until the next key or until the window loses the focus. After the name, a tab has one mark:

- A small block with a number — Errors in the file (`9+` above nine)
- `●` — Unsaved changes. A file with errors shows only their number; closing it still asks first

Files with the same name also show the folders that tell them apart: `core/lib.rs`, `tui/lib.rs`. Plugin tabs show the plugin's title. The preview tab (`:help preview-tab`) has a dotted mark `┋` and an italic name. When the tabs don't fit, the bar shows the group with the current tab, and `‹3` and `5›` count the hidden ones on each side: click a count to go there. `showtabline`: `0` never, `1` with two or more tabs (default), `2` always. Theme keys: `tabline_fg`, `tabline_bg`, `tabline_active_fg`, `tabline_active_bg`, `tabline_fill_bg`, `tabline_hidden_fg`, `tabline_hover_fg`, `tabline_hover_bg`, `tabline_close_fg`, `tabline_preview_fg`. The number of errors has the colors of `diagnostic_error_block_bg`.

## Quickfix & Location Lists

- `:copen` / `:cclose` — Open / close the quickfix list
- `:cn` / `:cp` / `:cfir` / `:cla` / `:cc [n]` — Next, previous, first, last, entry `n`
- `:lopen` / `:lclose`, `:lnext` / `:lprev` / `:lfirst` / `:llast` / `:ll [n]` — The same for the window's location list
- `<CR>` — Go to the entry under the cursor

## Diff Mode & Scrollbind

- `:diffthis` — Compare this window
- `:diffoff` / `:diffoff!` — Stop, in this window / in the tab
- `:diffsplit <file>` — Compare with a file, side by side
- `:windo diffthis` — Compare every window in the tab
- `]c` / `[c` — Next / previous change
- `:set scb` / `:set noscb` / `:set scb!` — Scroll windows together
