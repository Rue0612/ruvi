# Ex Commands, `:confirm`, `:cq` & `:set`

`:` opens the command line, `<CR>` runs it, `<Esc>` or `<C-c>` cancels.

`<C-v>` (or `<C-q>`) types the next key as it is, or a character by its code, here and in a search: `:norm A;<C-v><Esc>0x` ends the insert and goes on, `:s/, /<C-v><CR>/` breaks the line, `<C-v>u00e9` types `é`. A key such as `<Esc>` shows as its code, `<U+001B>`.

A command's name works in any case: `:packages` and `:Packages` are the same, and so are a plugin's. What follows the name keeps its case. The one exception is Vim's `:tabN` (previous tab), which is not `:tabn` (next tab).

## Files and quitting

- `:w [file]` / `:w! [file]` — Save, or write a copy to `file` / force (`:help files`)
- `:q` / `:q!` — Close the window, and the file if nothing else shows it (`:help open-files`); the last window quits. With unsaved changes `:q` asks first (`:help confirm`); `:q!` drops them
- `:wq` / `:wq!` / `:x` / `:x!` — Save and quit
- `:qa` / `:qa!` / `:wqa` — Quit all / discard all / save all and quit
- `:wa` (`:wall`) — Save every changed file. One without a name can't be written: the others are, then an error says so (`:wqa` doesn't quit)
- `:cq` / `:cquit` — Quit at once with exit code `1`, saving nothing
- `:e [file]` — Open a file in its own tab, or go to the tab it has
- `:e!` — Reload from disk, dropping unsaved changes. `u` brings them back
- `:lsprename {name}` — Rename the symbol under the cursor (`:help lsp`)
- `:checkhealth` / `:che` — Find what doesn't work, and how to fix it. Problems come first, errors before warnings; what works is folded below, one line for each part of Ruvi (`za` opens it). It looks at your settings, terminal and clipboard, the programs Ruvi uses, the languages of the open files, language servers and plugins. It starts no program and uses no network
- `:lspinfo` — Show the language servers: running, starting, failed, untrusted and off-limits
- `:lsprestart [server]` — Stop and start the language servers (or one), also one that failed to start
- `:trust [path]` — Trust the active workspace folder, or the existing folder `path`, so language servers can start
- `:trust libraries` — Ask again whether this project's servers can answer in library files (`:trust ./libraries` is a folder)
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
- `:ls` / `:buffers` — List the open files, one on each row
- `:b {name}` / `:buffer` — Go to the open file with that in its name. When several have it, it must start the name, end it, or be all of it
- `:b {number}` — By the number in `:ls`; `:b #` goes to the file before this one
- `:enew` — An empty text without a name, in a tab of its own
- `:saveas {file}` — Save as another file and go on in it. `!` replaces a file that exists (`:help files`)

## Message History (`:messages`)

Ruvi keeps the last 500 messages, except questions.

- `:messages` / `:mes` — Show them, newest last
- `:messages clear` — Empty the history

## Command-line Completion (`cmdline-completion`)

`:` opens a popup with matching commands, built-in ones first, then plugin ones (`:help plugin-commands`). The match is fuzzy; exact and prefix matches come first. It also completes:

- files for `:e`, `:w`, `:sp`, `:vs`, `:tabnew`, `:diffsplit`, `:saveas`, `:r` (`~/` works; hidden files after a leading `.`)
- open files for `:b`
- `:help` tags, `:set` options, and commands after `:confirm`
- arguments of plugin commands (`:help plugin-completion`)

Ranges and `:s/…/…/` show no popup.

- `<Tab>` / `<C-n>` — Next candidate
- `<S-Tab>` / `<C-p>` — Previous one; past the first, your text comes back. With no popup, `<C-n>` / `<C-p>` go through history
- `<C-e>` — Close the popup until the next edit

Options: `:help cmdline_completion.enabled`, then `max_items`, `visible_rows` and `min_chars`. Theme keys: `float_bg`, `float_fg`, `dialog_selected_bg`, `plugin_muted_fg`.

## Commands on Lines (`:g`, `:norm`, `:sort`)

They work as in Neovim, on the lines of a range or on the cursor's line. `u` undoes a whole command line at once. `<C-c>` stops a long `:g` or `:norm`; what it did so far stays, and `u` takes it back.

- `:d [reg] [count]` / `:y [reg] [count]` — Delete / yank
- `:m {line}` / `:t {line}` (`:co`) — Move / copy below that line (`:m0` is the top, `:m$` the end)
- `:>` / `:<` — Indent / dedent; `:>>` goes two levels
- `:j[!] [count]` — Join lines; `!` leaves the blanks alone
- `:pu[!] [reg]` — Put a register below the line, or above with `!`
- `:r [file]` — Put a text file below the line (`:0r header` above the first), or the one you are editing as it is on disk
- `:norm[!] {keys}` — Type Normal mode keys, on each line when there is a range (`:%norm A;`). `!` leaves out your own shortcuts
- `:sort[!] [i][u][n][f][x][o][b] [/pattern/ [r]]` — Sort lines, all of them without a range. `!` reverses, `i` ignores case, `u` drops repeated lines, `n` sorts by number, `f` by decimal, `x` / `o` / `b` by hexadecimal, octal or binary. It skips what the pattern matches, or sorts by it with `r`
- `:retab[!] [N]` — Rewrite the blanks that have a tab in them, in the whole file without a range: as spaces with `expandtab`, else as tabs. `!` turns runs of spaces into tabs too. With `N`, that is the tab width from then on, and the text still lines up
- `:g/pattern/command` — Run a command on every line that matches (`:g/TODO/d`)
- `:v/pattern/command` or `:g!` — On every line that doesn't

A command in `:g` works on the text: it can't open screens or run plugin commands.

### Ranges

`:12` goes to line 12. One address or two before a command choose its lines:

- `5`, `.` (this line), `$` (last line), `%` (all), `'a` (mark), `'<,'>` or `*` (selection)
- `/pattern/` / `?pattern?` — The next / previous line that matches
- `+2` / `-2` after an address, or alone from the cursor
- `2,5` — From one to the other. With `;` the second counts from the first (`/fn/;+3`)

### Several commands (`|`)

`:g/a/d | w` and `:1d | $d` run one command after the other, up to the first error. In `:g`, `:norm` and `:!` the `|` belongs to them, as it does in a plugin's command. Write `\|` for a `|` in an argument.

## Programs (`:!`)

A line you type at the `:` prompt can run a program. It takes the whole line, `|` included.

- `:!{command}` — Run it and show what it prints, errors included, in a read-only view
- `:[range]!{command}` — Give it those lines and put what it prints in their place (`:%!sort`, `:'<,'>!column -t`)
- `:[range]r !{command}` (`:read`) — Put what it prints below the line (`:r !date`, `:0r !cat header`)
- `:[range]w !{command}` (`:write`) — Give it those lines, all of them without a range, and show what it prints (`:w !wc`). It saves nothing and leaves the text alone
- `!{motion}`, `!!`, or `!` on a selection — Write the lines on the `:` line, where you type the program for them (`!ip` and then `sort<CR>`). Then `!` and `<CR>` is the last program again
- `:!{command} &` — Leave it running and go on at once
- `:!!` — Run the last one again; `:!! -l` adds to it

It runs with `$SHELL -c`, or `/bin/sh` without one, in the working directory (`:pwd`). It is your own program, as in a terminal: outside the sandbox of plugins and agents, with your files, environment and network.

- **Only what you type and confirm with `<CR>` runs.** A plugin, an agent, a shortcut, a macro, `.`, `:g` and `:norm` can't run a program, and a paste waits for your `<CR>`
- **`<C-c>` stops it** and what it started. Until then Ruvi waits for it
- **It has no keyboard.** One that asks for it, such as `sudo` for a password, is stopped: use a terminal (`<leader>tt`)
- **When it fails, is stopped or prints more than 64 MiB, `:%!` and `:r !` leave the text as it was** and say why. A search with no match also counts as failing: `:r !grep x file || true`
- `%` is not replaced by the file's name. Ruvi says so when a command has one by itself

## Working Directory (`:cd`, `:pwd`)

- `:cd {folder}` (`:chdir`) — Start relative names, `:!` and `<Tab>` completion from this folder. `:cd` alone goes home and `:cd -` goes back
- `:pwd` — Show it

Open files stay the same files. The file tree, the pickers and the plugins stay in the project Ruvi started in, and going to a folder doesn't trust it (`:help :trust`).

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
- `:e` (`:edit`), `:ls` (`:buffers`), `:bn` (`:bnext`), `:bp` (`:bprev`, `:bprevious`), `:bd` (`:bdelete`), `:ene` (`:enew`), `:sav` (`:saveas`)
- `:u` (`:undo`), `:red` (`:redo`), `:ea` (`:earlier`), `:lat` (`:later`) — `:help undo`
- `:marks`, `:ju` (`:jumps`) — `:help marks`
- `:mes` (`:messages`) — `:help :messages`
- `:conf` (`:confirm`) — Ask about unsaved changes
- `:noh` (`:nohlsearch`) — Clear the search highlight
- `:s` (`:substitute`), `:&`, `:&&`, `:~` — `:help search`; they take a range
- `:d` (`:delete`), `:y` (`:yank`), `:m` (`:move`), `:t` (`:co`, `:copy`), `:>`, `:<`, `:j` (`:join`), `:pu` (`:put`), `:norm` (`:normal`), `:sor` (`:sort`), `:ret` (`:retab`), `:g` (`:global`), `:v` (`:vglobal`) — They take a range
- `:!`, `:r !` (`:read`), `:w !` (`:write`) — Run a program; they take a range
- `:r` (`:read`) — Put a file below the line; it takes a range
- `:cd` (`:chd`, `:chdir`), `:pw` (`:pwd`) — The working directory
- `:sp` (`:split`), `:vs` (`:vsplit`), `:clo` (`:close`), `:on` (`:only`)
- `:tabnew` (`:tabe`, `:tabedit`), `:tabc` (`:tabclose`), `:tabn` (`:tabnext`), `:tabp` (`:tabprev`, `:tabprevious`, `:tabN`)
- `:cn` (`:cnext`), `:cp` (`:cprev`, `:cprevious`), `:cfir` (`:cfirst`), `:cla` (`:clast`), `:cc`, `:cope` (`:copen`), `:ccl` (`:cclose`)
- `:lne` (`:lnext`), `:lp` (`:lprev`, `:lprevious`), `:lfir` (`:lfirst`), `:lla` (`:llast`), `:ll`, `:lop` (`:lopen`), `:lcl` (`:lclose`)
- `:diffthis`, `:diffoff`, `:diffs` (`:diffsplit`), `:windo diffthis`
- `:h` (`:help`) — Open a topic, option, key or command
- `:packages` — Package screen (`:help packages`)
- `:se` (`:set`) — `:set wrap?` is not supported
