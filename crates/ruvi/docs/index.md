# Ruvi Help Index

`:help <topic>` (or `:h`) opens a topic. `:help <name>` jumps to any option (`:help scrolloff`), theme key (`:help folded_bg`), key (`:help <C-w>s`), command (`:help :sp`) or flag (`:help --list-grammars`).

## Topics

- `index` (`help`, `overview`) — This page
- `motions` (`navigation`, `text-objects`) — Movement, marks and text objects
- `editing` (`insert`, `visual`, `macros`, `registers`, `undo`, `invisible`) — Changing text
- `search` (`substitute`, `regex`, `inccommand`) — Search and `:s`
- `ex` (`commands`, `confirm`, `cquit`, `set`) — `:` commands
- `splits` (`windows`, `tabs`, `quickfix`, `diff`) — Windows, tabs, lists and diff
- `files` (`file_tree`, `persistence`, `editorconfig`, `watcher`) — File tree, pickers and saved state
- `config` (`themes`, `keymaps`, `lsp`, `servers`) — Settings, keymaps and language servers
- `options` (`config.toml`) — Every option
- `theme` (`colors`, `syntax-groups`) — Theme keys
- `keys` (`keymap`, `mappings`) — Every default key
- `packages` (`packages.lock`, `sync`, `rollback`) — Grammars, servers and plugins
- `plugin-api` (`ruvi-plugin.toml`, `capabilities`) — Writing a plugin
- `agents` (`worktrees`) — Agents, from the ruvi-harness plugin
- `review` (`code-review`, `hunk`) — Code review bindings, navigation and finishing
- `cli` (`flags`, `install-grammar`) — Command line
- `install` (`uninstall`) — Install, update and remove Ruvi

## First keys

- `<Space>` — Leader key
- `\` — File tree
- `<leader>sf` / `<leader>sg` — Find a file / text
- `<Esc>` — Normal mode, or clear the search highlight
- `<C-Left/Down/Up/Right>` — Move between windows
- `<C-z>` — Suspend Ruvi
- `:h <topic>` — Help
- `:q` / `:q!` / `:wq` / `:cq` — Quit / discard / save and quit / quit with exit code `1`
