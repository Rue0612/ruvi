# 0032. Harness chat: blocks, modes and pending list

- Status: accepted
- Decided: 2026-12-23

## Context
The harness chat (0022) is a plain-text log: user, agent, tools, reviews and
questions look alike, and no single message can be acted on. Vim stays in
ruvi-modal (0011); UI stays reusable (0010).

## Decision
1. Blocks: the plugin sends typed blocks (`user`, `agent`, `tool`,
   `turn_meta`, `review`, `review_ended`, `question`, `permission`, `notice`)
   with plain text; ruvi draws them from the theme and escapes all text.
   The chat is its own view, drawn by ruvi like the map tab (0031), not a
   buffer; moving, search and copy are written for it.
2. Normal mode: j/k move by block. `chat_move = "mixed"` (default) skips a
   block that fits in `chat_block_max_height` (default `0.5` of the window)
   and walks a taller one line by line; `"block"` and `"line"` always do one.
   Enter opens the block (review: review and map tab; tool: the file at the
   change; question: its answer). yy copies, gg/G, `/` searches.
3. Insert mode: i/a focus the input; Esc leaves.
4. Visual mode: v marks or unmarks one message; i/a reply to the marked ones;
   Esc clears.
5. Mouse: a click moves to a block; one click on a review block opens it; a
   click in the input enters Insert.
6. Pending list: everything that waits on the user (unfinished review, agent
   question, permission ask, unsent reject reasons, failed turn), in the picker
   engine with the file picker's keys. Opens with `<leader>hp` or `p` in
   Normal mode, or a click on "N pending" in the statusline.
7. Marked messages reach the agent by name (review, hunk, file, command), as
   "your last message", or through a read tool over ruvi's history
   (`chat_read`, like `output_read`). Agent text never goes inside the
   user's words.
8. Actions are named (`chat.next_message`, ...) and every key can be changed
   in `[keymaps]`.
9. Colors: optional `transcript_*` theme keys, derived from the theme when
   unset (0033).

## Rationale
Typed blocks keep looks in the theme and give ruvi the message boundaries the
modes and the mouse need. Named actions keep Vim in ruvi-modal. Naming instead
of quoting keeps agent text out of the user's message.

## Alternatives rejected
- Plugin paints its own ranges: plugins look different and ruvi can't tell
  where a message starts.
- Blocks as lines of the transcript buffer: Vim keys come free, but every
  action has to map buffer lines back to blocks.
- Plugin colors or ANSI in the transcript: escape injection.
- First click selects, second opens; pending as reviews and questions only;
  `]p`/`[p`; `/` for pending; a pending line above the input; Visual as a
  Vim range.
- Marked messages as ids, first line, shortest prefix, turn number, always
  read by tool, full text in a context block, or a conversation branch.
- Chat colors from `cursorline_bg`/`visual_bg`: the editor's selection would
  change the chat.
