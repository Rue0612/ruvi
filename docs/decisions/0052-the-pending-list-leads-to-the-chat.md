# 0052. The pending list leads to the chat, and the chat to the map

Accepted, 2026-12-26. Extends [0032](./0032-harness-chat-blocks-modes-pending.md).

**Decision:**
- **The pending list also shows what waits outside the open chats,** such as an agent of a team or a plan. The plugin lists it with `ui/pending`.
- **`<CR>` goes straight to the chat, with the request selected.** `<C-t>` shows its card on the map instead, as it shows a file in the tree.
- **`<C-n>` in a chat goes to the next thing that waits,** in the order of the list, and starts again at its end. Nothing moves by itself after an answer.
- **A chat on a map says where it is,** in one line on top: the way to it, and the keys. `-` shows its card, as `-` goes out of a map.
- **That chat shows the minimap of [0031](./0031-review-code-and-map-views.md),** unchanged: same corner, size, key and options. The plugin sends the map with the chat's place, so the map tab doesn't have to be open. The minimap goes while it would cover text: a call that waits for a yes must be read whole.
- **A request is answered only in its chat,** in the block of [0045](./0045-questions-in-the-chat.md).
- An older Ruvi refuses `ui/pending` and `chat/place`, and the plugin goes on without them.

**Why:** several requests may wait for one agent or many. The list says which, the chat has what you need to decide and lets you ask the agent, and the map is one key away.

**Rejected:**
- A list at the side of the map: one more panel, and the answers in two places.
- A box over the map: the same request, without the conversation that explains it.
- From the list to the map and then to the chat: one more key for each request.
- `]p` and `[p`: 0032 rejected them. `n` is the search's.

## One key between the chat and the map (2026-12-27)

`m` in a chat sends `chat/map`, also when the chat has no place, so the plugin shows its map. `m` on a map of cards goes to the chat of that plugin used last. A review's map keeps `m` for its code. No new message: a plugin that only handles chats with a place ignores the rest.

**Rejected:** a key that works in every tab, which would take Vim's set mark from the code.
