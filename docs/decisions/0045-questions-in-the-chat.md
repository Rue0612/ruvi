# 0045. A question about an agent's work is asked in its chat

Accepted, 2026-12-26

**Decision:** `ui/confirm` takes an optional `chat: { tab, block }`. The question and its answers then go in that block of the plugin's chat, and nothing opens over the screen.
- **It never takes the keyboard.** Its keys work only while its block is selected and the text box doesn't have the keys: `<CR>` starts choosing and `<CR>` again picks, with the safe answer first. An answer's number or letter picks it without `<CR>`, unless `[keymaps]` uses that key in a chat. A click on an answer picks it.
- **You can answer what you could read:** the whole block must have been on the screen for `question_delay` (0036, 0044).
- **Ruvi writes the text** of the block from the question. If the plugin changes the block, the question ends without an answer.
- Outside the chat only `N pending` shows it (0032).

Without `chat`, or for another plugin, a question still opens a dialog. An older Ruvi ignores `chat` and opens the dialog too.

**Why:** a dialog interrupts you wherever you are. In the chat the question waits where the work is, and stays there with its answer.

**Rejected:**
- A dialog when you are in another tab: it interrupts again, and a question without an answer is a no.
- Only `<CR>` to answer: two more keys for every question.
- A new method for questions in a chat: the same question, answers and limits as `ui/confirm`.
