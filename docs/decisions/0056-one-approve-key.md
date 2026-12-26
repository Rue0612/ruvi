# 0056. One key says yes, and numbers pick nothing

Accepted, 2026-12-26.

**Decision:**
- **`y` is the yes of every question,** in dialogs and in a chat, shown on that answer. `[keymaps.dialog]` changes it.
- **In a chat** it approves only while the open question is selected, after `question_delay`. Elsewhere, and after `"+`, a count or in Visual mode, it copies.
- **Its case counts:** `Y` approves nothing.
- **A plugin names the yes** with `approveId`: "allow once" on a permission, never "always", and the recommended answer on a question. It is never the cancel choice.
- **A yes that deletes has no key,** such as removing a package: only `j` and `<CR>`.
- **Numbers pick nothing,** and an answer without a letter gets none. `j`, `k` and `<CR>` still choose.
- A question that opens by itself still waits for `question_delay`.

**Why:** a number typed for something else could allow a tool. `y` is the yes people expect. The cost is that `y` cannot copy the text of an open question.

**Rejected:**
- `Y`: safer against a stray copy, but harder to reach and to guess.
- `a`: it writes a message in the chat.
- A letter for each plugin's yes: nobody remembers them.
