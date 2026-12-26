# 0056. One key says yes, and numbers pick nothing

Accepted, 2026-12-26.

**Decision:**
- **`Y` is the yes of every question,** in dialogs and in a chat, shown on that answer. `[keymaps.dialog]` changes it.
- **Its case counts:** `y` approves nothing.
- **A plugin names the yes** with `approveId`: "allow once" on a permission, never "always", and the recommended answer on a question. It is never the cancel choice.
- **Numbers pick nothing,** and an answer without a letter gets none. `j`, `k` and `<CR>` still choose.
- A question that opens by itself still waits for `question_delay`.

**Why:** a number typed for something else could allow a tool. One capital is hard to type by accident and easy to learn.

**Rejected:**
- `y`: it copies in the chat (`yy`), and is typed all the time.
- `a`: it writes a message in the chat.
- A letter for each plugin's yes: nobody remembers them.
