# 0029. File deletion in `review/propose`

Accepted, 2026-12-18. Not built yet.

**Decision:** a change can be `{ "path", "delete": true }`, with no `edits` and no `buffer`; otherwise it fails with `-32602`. The path follows the usual rules.
- The review shows every line removed, as one hunk, marked as a deletion. A missing file is an error.
- A file open with unsaved changes refuses the change.
- Accepting moves the file to the trash and closes its buffer. `review/resolved` then has `deleted: true`.

**Why:** the review stays the one place where agent changes reach the user's files, and a deletion can be undone.

**Rejected:**
- No deletion: part of the change would need `git merge`.
- An empty file meaning deletion: an empty file is a valid result.
- A separate `review/delete`: splits one change in two.
- A permanent delete: every other delete in Ruvi goes to the trash.
