# 0022. Docked tab input and plugin transcript buffers

- Status: accepted
- Decided by: Rue, 2026-12-16

## Context
ruvi-harness needs a chat-style agent screen: the agent's reply streams in
while the user reads it, and a text box at the bottom takes the next message
(like opencode). Plugin views only react to fixed keys, so no plugin can take
free text. `editor/stream` needs an existing buffer and the `editor-write`
grant, which would let the harness write to any of the user's buffers.
ADR 0004 rules out side panels and splits: new screens open in tabs.

## Decision
- `tab/open` gets `transcript: bool` (default `false`). When `true`, the new
  tab shows one plugin-owned scratch buffer: no file, read-only to the user,
  never saved, and unlisted in buffer pickers. The result adds
  `buffer: BufferRef`. With only the `ui` grant, the plugin may run
  `editor/stream/*` on that buffer (and no other). The buffer goes away when
  the tab closes.
- New `ui/input/open { tab, prompt?, placeholder? } → { input }`: a text box
  docked at the bottom of that tab, drawn by Ruvi with theme colors, and part
  of the tab (never a float or split). It needs the `ui` grant and a tab the
  plugin opened. One input per tab.
- Editing: Insert-mode editing as in the command line (unicode width correct,
  wraps and grows upward up to a named max-rows constant, then scrolls).
  `<CR>` sends the text as notification `ui/input/submit { input, text }`,
  clears the box and keeps it open. `<C-j>` inserts a newline. `<Up>`/`<Down>`
  recall earlier entries (per input, bounded by a named constant). `<Esc>`
  leaves the box and focuses the transcript. `i`, `a` or `<CR>` in the
  transcript buffer focuses the box again.
- `ui/input/close { input }` from the plugin; `ui/input/closed { input }` from
  Ruvi when the tab closes or the plugin stops.
- Text is sanitized like every other plugin-facing text (`ui/sanitize.rs`).

## Rationale
- One generic, docked input is reusable (searches, commit messages, other chat
  plugins) and follows ADR 0010. A harness-specific chat view would put one
  plugin's screen into the core.
- The transcript buffer gives the reply real Vim motions, search and yank,
  while scoping writes to a buffer the plugin owns (least privilege; no
  `editor-write`).
- Docked to the tab keeps ADR 0004: one window on screen, no panels.

## Alternatives rejected
- A chat view kind in the core: harness-specific and not reusable.
- A side panel for the transcript (`PanelRight`): against ADR 0004 (Rue).
- Typing in a normal buffer and sending with an Ex command: brings back `:`
  for every message.
- Pre-filling the command line with `:Harness prompt <id> `: still the command
  line.
- Granting the harness `editor-write`: too broad for a zero-trust plugin.
