# Ex Commands, `:confirm`, `:cq` & `:set`

Enter Command mode with `:` and press `<CR>` to execute (`<Esc>` or `<C-c>` cancels).

## File & Quit Commands

- `:w [file]` / `:w! [file]` — Write active buffer (or force write)
- `:q` / `:q!` — Quit active window/editor (`:q` refuses dirty buffer with `E37`)
- `:wq` / `:wq!` / `:x` / `:x!` — Write and quit
- `:qa` / `:qa!` / `:wqa` — Quit all / force quit all / write all and quit
- `:wa` (`:wall`) — Write every modified buffer that has a file
- `:LspRename {name}` — Rename the symbol under the cursor through the language server (`:help lsp`)
- `:ReviewRejectHunk {reason}` / `:ReviewRejectFile {reason}` — In a plugin review, reject the change under the cursor / every change of the file, with the reason the plugin passes on to its agent (`:help keys`, "Plugin review")
- `:cq` / `:cquit` — Abort immediately with exit code `1` without saving or prompting
- `:e [file]` / `:e! [file]` — Open file or force-reload active buffer from disk

## Buffer Management

- `:bn` / `:bnext` — Switch to next open buffer
- `:bp` / `:bprev` — Switch to previous open buffer
- `:bd` / `:bd!` — Delete active buffer while preserving window splits
- `:ls` / `:buffers` — List open buffers

## Message History (`:messages`)

Every message the command line shows (errors, `:s` results, plugin
notifications, warnings) is kept in a history of the last 500 messages; the
oldest is dropped first. Questions waiting for an answer, like the `:confirm`
prompt, are not kept.

- `:messages` / `:mes` — Show the history in a read-only window, newest last,
  with the cursor on the newest. Nothing opens when the history is empty.
- `:messages clear` — Empty the history

## Command-line Completion (`cmdline-completion`)

Typing `:` opens a popup above the command line with the commands that
match what you typed, each with a short description and its short names.
Commands that plugins add (`:help plugin-commands`) are listed after the
built-in ones, with the description from the plugin's manifest.
Matching is fuzzy (the same matcher as the file picker); exact and prefix
matches come first. After the command name it completes arguments:

- file paths for `:e`, `:w`, `:sp`, `:vs`, `:tabnew`, `:diffsplit` (hidden
  files only when you type a leading `.`; `~/` works)
- `:help` tags
- `:set` option names
- command names after `:confirm`
- the arguments of plugin commands: values the plugin lists in its manifest
  and, while it runs, values it gives when asked (`:help plugin-completion`)

Ranges and `:s/…/…/` get no popup. Keys (Command-line mode):

- `<Tab>` / `<C-n>` — select the next candidate and put it on the line
- `<S-Tab>` / `<C-p>` — select the previous one; past the first, the text
  you typed comes back. Without a popup `<C-n>` / `<C-p>` step through history
- `<C-e>` — close the popup until the next edit
- keep typing to accept the selection and narrow the list; `<CR>` runs the line

Colors come from the theme (`float_bg`, `cursorline_bg`, `which_key_group_fg`,
`which_key_separator_fg`). Turn the popup off with `cmdline_completion.enabled =
false` under `[cmdline_completion]` in `config.toml`; `max_items`,
`visible_rows` and `min_chars` tune it (`:help cmdline_completion.enabled`).

## `:confirm` Interactive Prompt

- `:confirm <cmd>` (e.g. `:confirm q`, `:confirm qa`, `:confirm bd`, `:confirm e!`)
- Prompts `[S]ave / [D]iscard / [C]ancel` when target buffers have unsaved modifications:
  - `s` / `y` — Save dirty buffer(s) and execute command
  - `d` / `n` — Discard changes (force variant) and execute command
  - `c` / `<Esc>` — Cancel and return to Normal mode
- `:set confirm` / `:set noconfirm` controls prompting on `:q`/`:qa`/`:bd`/`:e`

## `:set` Options

Every option below is a `config.toml` key (`:help options`), except
`scrollbind`, which ties two windows together for one session. `:set`
changes an option until Ruvi exits; config.toml stays the source.

- Boolean options (`:set opt`, `:set noopt`, `:set opt!`):
  `wrap`, `number` (`nu`), `relativenumber` (`rnu`), `ignorecase` (`ic`),
  `smartcase` (`scs`), `hlsearch` (`hls`), `wrapscan` (`ws`), `list`,
  `cursorline` (`cul`), `scrollbind` (`scb`), `expandtab` (`et`),
  `confirm` (`cf`), `autoread` (`ar`)
- Numeric options: `tabstop=<N>` (`ts`), `shiftwidth=<N>` (`sw`), `scrolloff=<N>` (`so`)
- Preview option: `inccommand=split` / `inccommand=nosplit`
- `:h [topic]` / `:help [topic]` — Open embedded documentation

## Full Command List

Every Ex command with its accepted aliases. A leading range works on `:s`.

- `:w` (`:write`), `:wq`, `:x` (`:xit`), `:wa` (`:wall`), `:wqa` (`:wqall`), `:q` (`:quit`), `:qa` (`:qall`), `:cq` (`:cquit`)
- `:e` (`:edit`), `:ls` (`:buffers`), `:bn` (`:bnext`), `:bp` (`:bprev`, `:bprevious`), `:bd` (`:bdelete`)
- `:mes` (`:messages`) — `:help :messages`
- `:conf` (`:confirm`) — Prompt instead of failing on unsaved changes
- `:noh` (`:nohlsearch`) — Clear search highlight
- `:s` (`:substitute`) — `:help search`
- `:sp` (`:split`), `:vs` (`:vsplit`), `:clo` (`:close`), `:on` (`:only`)
- `:tabnew` (`:tabe`, `:tabedit`), `:tabc` (`:tabclose`), `:tabn` (`:tabnext`), `:tabp` (`:tabprev`, `:tabprevious`, `:tabN`)
- `:cn` (`:cnext`), `:cp` (`:cprev`, `:cprevious`), `:cfir` (`:cfirst`), `:cla` (`:clast`), `:cc`, `:cope` (`:copen`), `:ccl` (`:cclose`)
- `:lne` (`:lnext`), `:lp` (`:lprev`, `:lprevious`), `:lfir` (`:lfirst`), `:lla` (`:llast`), `:ll`, `:lop` (`:lopen`), `:lcl` (`:lclose`)
- `:diffthis`, `:diffoff`, `:diffs` (`:diffsplit`), `:windo`
- `:h` (`:help`) — Open a topic, option, key or command: `:help scrolloff`, `:help dd`, `:help :s`
- `:Packages` — Install, update, remove and roll back grammars and language servers (`:help packages`)
- `:se` (`:set`) — Options listed above; `:set wrap?`-style queries are not supported
