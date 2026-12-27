# 0029. File deletion in `review/propose`

Accepted, 2026-12-18. Built 2026-12-27.

**Decision:** a change can be `{ "path", "delete": true }`, with no `edits` and no `buffer`; otherwise it fails with `-32602`. The path follows the usual rules.
- The review shows every line removed, as one hunk, marked as a deletion. A missing file is an error.
- A file open with unsaved changes refuses the change.
- Accepting moves the file to the trash and closes its buffer. `review/resolved` then has `deleted: true`.
- Nothing goes before the user finishes the review, and the question at the end always names the files that go. Other files are written first, so code that moved is in its new file before the old one goes.
- The file stays, and the review stays open, when it is not byte for byte what the review showed, has unsaved changes, is ignored by Git, is now behind a link, is another name of a file in the same review, or can't be shown whole (binary, not UTF-8, too large).
- A path that goes through a link is refused, even when it leads into the project.
- The old text shows in place of the proposal, and can't be edited. In the review's tab it always has its own window.

**Why:** the review stays the one place where agent changes reach the user's files, and a deletion can be undone.

**Rejected:**
- No deletion: part of the change would need `git merge`.
- An empty file meaning deletion: an empty file is a valid result.
- A separate `review/delete`: splits one change in two.
- Deleting ignored files too: Git has no copy of them, so the trash would be the only one.
- A permanent delete: every other delete in Ruvi goes to the trash.

**Limits:** a rename is a new file and a deleted one, each with its own answer. The plugin is not told when the user takes a file back out of the trash.
