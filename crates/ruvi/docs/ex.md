# Ex Commands, `:confirm`, `:cq` & `:set`

`:` opens the command line, `<CR>` runs it, `<Esc>` or `<C-c>` cancels.

A command's name works in any case: `:packages` and `:Packages` are the same, and so are a plugin's. What follows the name keeps its case. The one exception is Vim's `:tabN` (previous tab), which is not `:tabn` (next tab).

## Files and quitting

- `:w [file]` / `:w! [file]` — Save, or write a copy to `file` / force (`:help files`)
- `:q` / `:q!` — Close the window, and the file if nothing else shows it (`:help open-files`); the last window quits. With unsaved changes `:q` asks first (`:help confirm`); `:q!` drops them
- `:wq` / `:wq!` / `:x` / `:x!` — Save and quit
- `:qa` / `:qa!` / `:wqa` — Quit all / discard all / save all and quit
- `:wa` (`:wall`) — Save every changed file. One without a name can't be written: the others are, then an error says so (`:wqa` doesn't quit)
- `:cq` / `:cquit` — Quit at once with exit code `1`, saving nothing
- `:e [file]` — Open a file in its own tab, or go to the tab it has
- `:e!` — Reload from disk, dropping unsaved changes
- `:lsprename {name}` — Rename the symbol under the cursor (`:help lsp`)
- `:lspinfo` — Show the language servers: running, starting, failed, untrusted and off-limits
- `:lsprestart [server]` — Stop and start the language servers (or one), also one that failed to start
- `:trust [path]` — Trust the active workspace folder, or the existing folder `path`, so language servers can start
- `:plugins` — Show external plugin states, crash counts, and last errors
- `:pluginrestart [name]` — Stop and start an external plugin, or all that ran, also one turned off after crashes
- `:pullrequest {number} [base]` — Read a pull request of this project's repository on GitHub, against the default branch or another `base` (`:help read-pull-request`). `:github pulls` lists them (`:help pull-requests`)
- `:reviewrejecthunk {reason}` / `:reviewrejectfile {reason}` — Reject a change / a whole file in a plugin review, with the reason for its agent (`:help keys`)
- `:reviewtitle {title}` — Name the pull request of a plugin review, and ask again about sending it (`:help review-pull-request`)

## Open Files

Every open file has a tab (`:help open-files`).

- `:bn` / `:bnext` — Next tab
- `:bp` / `:bprev` — Previous tab
- `:bd` — Close the file and its windows; asks first with unsaved changes
- `:bd!` — Close it and drop the changes
- `:ls` / `:buffers` — List the open files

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

A command that would lose unsaved changes asks first:

- `s` **Save** — Save and go on. With several files, it saves them all. Not offered when one has no name
- **Close without saving** — Drop the changes. It has no letter: choose it with `j` / `k` and `<CR>`
- `c` **Cancel** — Also `<Esc>`

Several files are asked about in one question that names them. A save that fails never quits.

- `confirm` in `config.toml`, or `:set confirm` / `:set noconfirm` — Ask when quitting (`:q`, `:qa`, `:wq`, `:x`, `ZZ`) or `:e` with no file would lose changes (on by default), or fail with `E37`
- `:confirm <cmd>` — Ask for this command even with `noconfirm` (`:confirm qa`)

Closing a file with unsaved changes while others stay open always asks.

When a save that was waiting for the formatter fails while you type a command, `<CR>` shows the error instead of running it.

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
- `:packages` — Package screen (`:help packages`)
- `:se` (`:set`) — `:set wrap?` is not supported
