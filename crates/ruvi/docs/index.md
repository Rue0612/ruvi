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
- `options` (`config.toml`) — Every config option with type, default and example
- `theme` (`colors`, `syntax-groups`) — Theme file keys, syntax groups and file icon kinds
- `keys` (`keymap`, `mappings`) — Every default key by mode
- `packages` (`packages.lock`, `sync`, `rollback`) — Grammars, language servers and plugins: lockfile, sync, update, rollback
- `plugin-api` (`ruvi-plugin.toml`, `capabilities`) — Writing external plugins: manifest, permissions and protocol
- `agents` (`worktrees`) — Agent worktrees, from the ruvi-harness plugin
- `cli` (`flags`, `install-grammar`) — Command-line flags
- `install` (`uninstall`) — Installing, updating and removing Ruvi

`:help <name>` also jumps straight to any option (`:help scrolloff`,
`:help statusline.style`), theme key (`:help folded_bg`), key (`:help <C-w>s`),
Ex command (`:help :sp`) or flag (`:help --list-grammars`).

## Quick Keybindings

- `<Space>` — Leader key (`<leader>uw` toggles soft line wrapping)
- `\` — Toggle the floating File Tree explorer
- `<Esc>` — Return to Normal mode / clear search highlights (`hlsearch`)
- `<C-Left/Down/Up/Right>` — Focus adjacent split window
- `<C-z>` — Suspend terminal process (`SIGTSTP` on Unix)
- `:h <topic>` — Open help topic
- `:q` / `:q!` / `:wq` / `:cq` — Quit, force quit, write-quit, or abort with exit code `1`
