# 0044. A question that opens by itself waits until you stop typing

Accepted, 2026-12-26

**Decision:** a question you didn't ask for (from a plugin, a package change, folder trust, a recovery copy) opens only when no key was pressed for `question_delay` (500 ms by default), and never while the focused text box of a tab holds a text.
- While a plugin's window is in front, it opens whatever is under it, a half-written text too. The window takes every key and has no place to type, so nobody writes then, and the question may be about that window (2026-12-29).
- It takes its first key or click only after it was on the screen for the same time, and a first key only after a pause. Until then `<Esc>` does nothing either, an exception to 0036: `<Esc>` also ends typing.
- A question you asked for, such as finishing a review, opens and takes keys at once.
- What waits is still shown as `N pending` in the statusline, when the plugin's chat reports it.

**Why:** a question should be read before it is answered, and should not cut a message in two.

**Rejected:**
- Only a delay after it opens: the dialog would still interrupt a half-written message.
- Only waiting for an empty text box: you also type in files, commands and lists.
- A key to open each question: one more step for every answer.
