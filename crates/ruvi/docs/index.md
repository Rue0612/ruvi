# Ruvi Help Index

Welcome to **Ruvi**, a lightweight modal terminal text editor written in Rust.

## Help Topics

Run `:help <topic>` (or `:h <topic>`) to open any topic below:

- `index` (`help`, `overview`) — This overview and topic index
- `motions` (`navigation`, `text-objects`) — Cursor movement, counts, marks, and text objects
- `editing` (`insert`, `visual`, `macros`, `registers`, `undo`) — Insert, Visual, operators, dot-repeat, and undo
- `search` (`substitute`, `regex`, `inccommand`) — `/`, `?`, `n`, `N`, `*`, `#`, `:s`, and live preview
- `ex` (`commands`, `confirm`, `cquit`, `set`) — Ex commands, `:confirm`, `:cq`, and `:set`
- `splits` (`windows`, `tabs`, `quickfix`, `diff`) — Windows, tabpages, quickfix/loclist, and diff mode
- `files` (`file_tree`, `persistence`, `editorconfig`, `watcher`) — File Tree (`\`), undofile, recovery, and `.editorconfig`
- `config` (`themes`, `keymaps`, `lsp`, `servers`) — `config.toml`, XDG directories, themes, keybindings, and language servers

## Quick Keybindings

- `<Space>` — Leader key (`<leader>uw` toggles soft line wrapping)
- `\` — Toggle the floating File Tree explorer
- `<Esc>` — Return to Normal mode / clear search highlights (`hlsearch`)
- `<C-Left/Down/Up/Right>` — Focus adjacent split window
- `<C-z>` — Suspend terminal process (`SIGTSTP` on Unix)
- `:h <topic>` — Open help topic
- `:q` / `:q!` / `:wq` / `:cq` — Quit, force quit, write-quit, or abort with exit code `1`
