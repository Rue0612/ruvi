# 0164. The user edits the text of a pull request in Ruvi

Proposed, 2027-01-01. Adds to [0122](./0122-an-accepted-review-becomes-a-pull-request.md) and [0161](./0161-a-plugin-opens-the-pull-request.md).

**Decision:** the question before a pull request opens its title and description as one text in a tab, as Git does with a commit: the first line is the title. `:w` goes back to the question with the text, and `:q!` without it.

- **Nothing is written to disk.** The text is a draft that Ruvi takes back.
- **The question starts over after an edit,** so what goes to GitHub is read to its end before the yes, also when the user wrote it.
- **The user's text stays** when the review changes after the edit, and the question then says that it is older. It does so for a title and for a description, when the plugin says something else by then or other code is accepted. What the user saved without a change is still the plugin's.
- **One text for each review.** Editing again goes to the one that is open. Those of other reviews stay open beside it, and each goes back to its own question.
- **Editing and "Keep reviewing" don't wait for the end of the question.** They send and change nothing. `<CR>` still waits. Only Ruvi can mark such an answer: a plugin can't, so [0036](./0036-long-questions-scroll.md) stays as it is for their questions.
- **Each answer says what happens,** and one that waits says for what.

**Why:** only the title could be changed, on the command line. Who wanted another description had to change it on GitHub, where it had already been published.

**What it changes for safety:** the plugin's text is no longer the only one that can leave. Two answers work earlier than before, and neither sends anything. Ruvi doesn't look for secrets in the text, as it didn't before.

**Rejected:**
- Edit inside the question: it would need a second editor without the user's keys.
- Drop the user's text when the review changes: what they wrote would be gone without a word.
