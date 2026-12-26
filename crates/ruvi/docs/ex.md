# Ex Commands, `:confirm`, `:cq` & `:set`

`:` opens the command line, `<CR>` runs it, `<Esc>` or `<C-c>` cancels.

## Files and quitting

- `:w [file]` / `:w! [file]` — Save, or write a copy to `file` / force (`:help files`)
- `:q` / `:q!` — Close the window; the last one quits (`E37` with unsaved changes)
- `:wq` / `:wq!` / `:x` / `:x!` — Save and quit
- `:qa` / `:qa!` / `:wqa` — Quit all / discard all / save all and quit
- `:wa` (`:wall`) — Save every changed file that has a name
- `:cq` / `:cquit` — Quit at once with exit code `1`, saving nothing
- `:e [file]` / `:e! [file]` — Open a file / reload from disk
- `:LspRename {name}` — Rename the symbol under the cursor (`:help lsp`)
- `:LspInfo` — Show the language servers: running, starting, failed, untrusted and off-limits
- `:LspRestart [server]` — Stop and start the language servers (or one), also one that failed to start
- `:Trust [path]` — Trust the active workspace folder, or the existing folder `path`, so language servers can start
- `:Plugins` — Show external plugin states, crash counts, and last errors
- `:PluginRestart [name]` — Stop and start an external plugin, or all that ran, also one turned off after crashes
- `:ReviewRejectHunk {reason}` / `:ReviewRejectFile {reason}` — Reject a change / a whole file in a plugin review, with the reason for its agent (`:help keys`)

## Buffer Management

- `:bn` / `:bnext` — Next buffer
- `:bp` / `:bprev` — Previous buffer
- `:bd` / `:bd!` — Close the buffer, keep the windows
- `:ls` / `:buffers` — List buffers

## Message History (`:messages`)

Ruvi keeps the last 500 messages, except questions.

- `:messages` / `:mes` — Show them, newest last
- `:messages clear` — Empty the history

## Command-line Completion (`cmdline-completion`)

`:` opens a popup with matching commands, built-in ones first, then plugin ones (`:help plugin-commands`). The match is fuzzy; exact and prefix matches come first. It also completes:

- files for `:e`, `:w`, `:sp`, `:vs`, `:tabnew`, `:diffsplit` (`~/` works; hidden files after a leading `.`)
- `:help` tags, `:set` options, and commands after `:confirm`
- arguments of plugin commands (`:help plugin-completion`)

Ranges and `:s/…/…/` show no popup.

- `<Tab>` / `<C-n>` — Next candidate
- `<S-Tab>` / `<C-p>` — Previous one; past the first, your text comes back. With no popup, `<C-n>` / `<C-p>` go through history
- `<C-e>` — Close the popup until the next edit

Options: `:help cmdline_completion.enabled`, then `max_items`, `visible_rows` and `min_chars`. Theme keys: `float_bg`, `cursorline_bg`, `which_key_group_fg`, `which_key_separator_fg`.

## `:confirm` Interactive Prompt

- `:confirm <cmd>` — Ask about unsaved changes instead of failing (`:confirm q`, `:confirm qa`, `:confirm bd`, `:confirm e!`)
  - `s` / `y` — Save and go on
  - `d` / `n` — Discard and go on
  - `c` / `<Esc>` — Cancel
- `:set confirm` / `:set noconfirm` — Always ask on `:q`, `:qa`, `:bd` and `:e`, or don't (the default for now)

## `:set` Options

`:set` lasts until Ruvi exits. Every option is also a `config.toml` key (`:help options`), except `scrollbind`.

- On or off (`:set opt`, `:set noopt`, `:set opt!`): `wrap`, `number` (`nu`), `relativenumber` (`rnu`), `ignorecase` (`ic`), `smartcase` (`scs`), `hlsearch` (`hls`), `wrapscan` (`ws`), `list`, `cursorline` (`cul`), `scrollbind` (`scb`), `expandtab` (`et`), `confirm` (`cf`), `autoread` (`ar`)
- Numbers: `tabstop=<N>` (`ts`), `shiftwidth=<N>` (`sw`), `scrolloff=<N>` (`so`)
- Preview: `inccommand=split` / `inccommand=nosplit` (`icm`)

## Full Command List

- `:w` (`:write`), `:wq`, `:x` (`:xit`), `:wa` (`:wall`), `:wqa` (`:wqall`), `:q` (`:quit`), `:qa` (`:qall`), `:cq` (`:cquit`)
- `:e` (`:edit`), `:ls` (`:buffers`), `:bn` (`:bnext`), `:bp` (`:bprev`, `:bprevious`), `:bd` (`:bdelete`)
- `:mes` (`:messages`) — `:help :messages`
- `:conf` (`:confirm`) — Ask about unsaved changes
- `:noh` (`:nohlsearch`) — Clear the search highlight
- `:s` (`:substitute`) — `:help search`; takes a range
- `:sp` (`:split`), `:vs` (`:vsplit`), `:clo` (`:close`), `:on` (`:only`)
- `:tabnew` (`:tabe`, `:tabedit`), `:tabc` (`:tabclose`), `:tabn` (`:tabnext`), `:tabp` (`:tabprev`, `:tabprevious`, `:tabN`)
- `:cn` (`:cnext`), `:cp` (`:cprev`, `:cprevious`), `:cfir` (`:cfirst`), `:cla` (`:clast`), `:cc`, `:cope` (`:copen`), `:ccl` (`:cclose`)
- `:lne` (`:lnext`), `:lp` (`:lprev`, `:lprevious`), `:lfir` (`:lfirst`), `:lla` (`:llast`), `:ll`, `:lop` (`:lopen`), `:lcl` (`:lclose`)
- `:diffthis`, `:diffoff`, `:diffs` (`:diffsplit`), `:windo diffthis`
- `:h` (`:help`) — Open a topic, option, key or command
- `:Packages` — Package screen (`:help packages`)
- `:se` (`:set`) — `:set wrap?` is not supported
