# Ex Commands, `:confirm`, `:cq` & `:set`

Enter Command mode with `:` and press `<CR>` to execute (`<Esc>` or `<C-c>` cancels).

## File & Quit Commands

- `:w [file]` / `:w! [file]` — Write active buffer (or force write)
- `:q` / `:q!` — Quit active window/editor (`:q` refuses dirty buffer with `E37`)
- `:wq` / `:wq!` / `:x` / `:x!` — Write and quit
- `:qa` / `:qa!` / `:wqa` — Quit all / force quit all / write all and quit
- `:wa` (`:wall`) — Write every modified buffer that has a file
- `:LspRename {name}` — Rename the symbol under the cursor through the language server (`:help lsp`)
- `:cq` / `:cquit` — Abort immediately with exit code `1` without saving or prompting
- `:e [file]` / `:e! [file]` — Open file or force-reload active buffer from disk

## Buffer Management

- `:bn` / `:bnext` — Switch to next open buffer
- `:bp` / `:bprev` — Switch to previous open buffer
- `:bd` / `:bd!` — Delete active buffer while preserving window splits
- `:ls` / `:buffers` — List open buffers

## `:confirm` Interactive Prompt

- `:confirm <cmd>` (e.g. `:confirm q`, `:confirm qa`, `:confirm bd`, `:confirm e!`)
- Prompts `[S]ave / [D]iscard / [C]ancel` when target buffers have unsaved modifications:
  - `s` / `y` — Save dirty buffer(s) and execute command
  - `d` / `n` — Discard changes (force variant) and execute command
  - `c` / `<Esc>` — Cancel and return to Normal mode
- `:set confirm` / `:set noconfirm` controls prompting on `:q`/`:qa`/`:bd`/`:e`

## `:set` Options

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
