# 0050. An open review follows your files

Accepted, 2026-12-26

**Decision:** with `review/update`, a plugin proposes an open review again, against your files as they are now. The review changes in its own tab.
- **Your answers stay** on each change that still does the same: it takes the same lines out and puts the same lines in, in the same place. Any other change waits for you again. When equal changes repeat and there are more or fewer than before, all of them wait.
- **The same place** is counted in your file, not by line number: Ruvi compares your file as it was with your file as it is now, and follows each line. Lines that come or go above, below or right beside a change ask nothing again. A change waits again when it goes to another part of the file, or when your file moved the lines it is in.
- **Your edits of the proposal stay.** Where the new proposal changes the same lines, yours stay and wait for your answer.
- **Your place stays:** the tab, the window and the line under the cursor. Undo in the proposal starts again from the update.
- A file the plugin leaves out stays in the review with nothing proposed.
- A question that was open about the review, such as "accept every change?", is void: a yes changes nothing and a message says why.
- If a file changed since the plugin read it, the update is refused and the review stays as it was.

With `review/undone`, Ruvi tells the plugin when code you accepted in a finished review leaves your files or comes back: you undo it, redo it, or close or reload its file without saving. The plugin can then propose the open reviews again. Ruvi keeps this only in memory, until the file closes.

**Why:** accepting one agent's review can change files that another open review also changes. Decision 0039 then refuses to apply the second one, and all your answers to it would be lost.

**Rejected:**
- Close the review and open another: you answer everything twice.
- Only test again and leave the review: it can't be applied.
- Say nothing on undo: a review tested with that code would still say it passed.
- Keep an answer by line number: other code may be on those lines now.
- Keep an answer wherever the same lines go: the same line can do something else in another place.
- Keep an answer only while the lines around the change are the same: every other change nearby would ask again.
