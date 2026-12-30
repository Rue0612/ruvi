# 0114. A chat shows tasks as lines

Accepted, 2026-12-30

**Decision:** two more kinds of block in a plugin's chat ([0032](0032-harness-chat-blocks-modes-pending.md)), for work that goes on apart from the chat, such as another agent.
- `subtask` is a branch (`├─`, `╰─`) of the message above it, with no empty row between them. `task` is the same line on its own.
- Each is one line: a mark for its state, a name, a title, and the state in the plugin's words at the right. The title is the block's text, so search and copy work on it. It is cut when there is no room, and never wrapped.
- The plugin sends the state (`working`, `waiting`, `done`, `failed`, `stopped`) and Ruvi picks the mark and the theme colors.
- `<CR>` or a click opens it (`chat/open`). `m` asks for the map with the block (`chat/map`), so that the plugin can show that task's card.
- A selected `task` shows those keys under it, as the user set them. The row for them is always there, so selecting a line moves nothing, and it is also the empty row before the next block.
- The agent's text starts with `●`, in every chat, so that branches have something to hang from and an answer is told from a note.

**Why:** Rue chose this drawing: many agents can run from one chat, and a panel for each would push the conversation off the screen.

**Limits:** a plugin that sends these kinds to an older Ruvi gets an error, as with every new kind.

**Rejected:**
- A panel for each task: three rows or more for something that says one word.
- Lines the plugin draws with text: it can't know the width, and the colors would not come from the theme.
- Keys the plugin declares for these lines: `<CR>` and `m` are enough.
