# 0063. Applying a review saves the files you have open too

Accepted, 2026-12-27

**Decision:** when a review is applied, every file with an accepted change is written to disk, open or not. Before, an open file changed only in its buffer.
- **Your unsaved changes in such a file are saved with it,** because the review was made on the text that has them. The question before applying names each of these files, and it is always asked when there is one.
- **Your files are checked first, all of them.** If an open file is not on disk what Ruvi last read or wrote there, nothing is applied and the message names it (0039). Your own `:w` during the review is no change.
- **A read-only file refuses the review,** open or not. A save replaces the file, so the system would not refuse it.
- **The disk comes before the buffer.** When a save fails, that file's buffer stays as it was. The message says which files were applied and which were not, and the review stays open for the rest.
- **What is written is what you reviewed.** Format on save doesn't run.
- **Undo** takes the change back in the buffer, as one step. The file on disk changes when you save.
- **Only where the plugin may reach:** an open file outside the project changes in its buffer, and you save it. The same goes for text without a file.

**Why:** with some files written and others not, the project on disk is half of the change. Tests, Git and the next agent then read a state that nobody made.

**Rejected:**
- Refuse while a file has unsaved changes: the way out is `:w` and finishing again, which writes the same text with more keys.
- Write only the agent's change and keep yours unsaved: the file would hold a text nobody reviewed.
- Save without saying that your changes go too: you may not have meant to save them yet.
- Save every open file: a review has no say in files it doesn't change.
