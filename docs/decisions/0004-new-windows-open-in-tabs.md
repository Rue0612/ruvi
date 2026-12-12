# 0004. New windows open in tabs; Shift+Tab switches like Alt+Tab; shared-session terminals

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
Rue wants the editor to stay clean with one window on screen. Vim splits the
screen for every new window (`:help`, quickfix, `:split`), and switching
between many windows by direction keys is slow. Rue also wants new windows to
be able to open in another terminal emulator window.

## Decision
- Every new window opens in a new tab after the current one by default:
  `:help`, quickfix/location/LSP lists, `:split`/`:vsplit`/`<C-w>s`/`<C-w>v`.
  `:diffsplit` still splits, since a diff needs both sides visible. Floats and
  plugin panels stay overlays.
- `[windows]` in `config.toml` sets this: `open` for every kind, with
  per-kind overrides `help`, `lists`, `split`, `diff` (`"tab"` or `"split"`).
- `<S-Tab>` in Normal mode switches windows like Alt+Tab: most recently used
  first, quick repeated presses go further back, across all tabs. Rebindable
  in `[keymaps]`. Insert mode and cmdline completion keep their `<S-Tab>`.
- A `"terminal"` mode will open the window in a new terminal emulator window
  that is a client of the SAME editor session (one state owner, thin
  clients), not a second independent Ruvi. Its transport and protocol get
  their own decision record before any code.

## Rationale
One visible window keeps focus; tabs are cheap to switch with an MRU key.
Per-kind overrides let users keep Vim splits where they like them. A shared
session keeps one owner of buffers, undo and versions, so AI agents, plugins
and the user never edit two copies of the same file and overwrite each other.

## Alternatives rejected
- Vim splits by default: clutters the screen, the opposite of the goal.
- `<S-Tab>` in fixed tabline order (like `gt`): Alt+Tab-style MRU reaches the
  last window in one press.
- A separate Ruvi per terminal: simple and cross-platform, but two copies of
  unsaved text can silently overwrite each other's edits (Rue, 2026-12-12).
