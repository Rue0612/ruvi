# 0032. Harness chat: blocks, modes and pending list

Accepted, 2026-12-23. Not built yet.

**Decision:**
- **Blocks:** the plugin sends typed blocks of plain text (`user`, `agent`, `tool`, `turn_meta`, `review`, `review_ended`, `question`, `permission`, `notice`). Ruvi draws them from the theme and escapes the text. The chat is its own view, drawn by Ruvi like the map tab (0031), not a buffer.
- **Normal mode:** `j` / `k` move by block. With `chat_move = "mixed"` (default), a block taller than `chat_block_max_height` (default `0.5` of the window) is walked line by line. `"block"` and `"line"` always do one. `yy` copies, `gg` / `G` go to the ends, `/` searches.
- **`<CR>`** opens the block: the review and its map, the file at a tool's change, or the answer to a question.
- **Insert mode:** `i` / `a` go to the input, `<Esc>` leaves.
- **Visual mode:** `v` marks or unmarks one message, `i` / `a` reply to the marked ones, `<Esc>` clears.
- **Mouse:** a click moves to a block, opens a review, or enters Insert in the input.
- **Pending list:** everything that waits on the user: unfinished reviews, questions, permissions, unsent reject reasons and failed turns. It uses the picker, and opens with `<leader>hp`, `p` in Normal mode, or a click on "N pending" in the statusline.
- **Marked messages** reach the agent by name (review, hunk, file, command), as "your last message", or through the `chat_read` tool. Agent text never goes inside the user's words.
- **Keys:** actions have names (`chat.next_message`), and every key is in `[keymaps]`.
- **Colors:** optional `transcript_*` theme keys (0033).

**Why:** today the chat is one plain log, where no message can be acted on. Typed blocks keep the look in the theme and tell Ruvi where each message starts. Names instead of quotes keep agent text out of the user's message.

**Rejected:**
- The plugin paints its own ranges: plugins look different, and Ruvi can't tell where a message starts.
- Blocks as lines of a buffer: Vim keys come free, but every action has to map lines back to blocks.
- Plugin colors or ANSI in the text: escape injection.
- First click selects, second opens.
- Pending with only reviews and questions, on `]p` / `[p` or `/`, or as a line above the input.
- Visual mode as a Vim range.
- Marked messages as ids, first line, shortest prefix, turn number, always a tool read, full text in a context block, or a branch of the conversation.
- Chat colors from `cursorline_bg` and `visual_bg`: the editor's selection would change the chat.
