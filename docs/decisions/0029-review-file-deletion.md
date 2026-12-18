# 0029. File deletion in `review/propose`

- Status: accepted
- Decided by: Rue, 2026-12-18 (direction chosen in ruvi-harness
  `docs/walkthrough-design.md` §8 decision 3; merging this record accepts
  the details)

## Context

`review/propose` takes `changes: [{ path | buffer, version?, edits }]`. A
change can create a file (a missing path reads as empty) and rewrite one,
but it cannot delete one: edits that remove every line leave an empty file
on disk. An agent that deletes files in its worktree therefore cannot hand
that part of its change to the user through a review; ruvi-harness would
have to list those files for `git merge` instead.

## Decision

Add an optional `delete: true` to a change, backward compatible
(`#[serde(default)]`):

- **Shape:** `{ "path", "delete": true }`. `edits` must be empty and
  `buffer` must not be set; anything else is invalid (`-32602`). The path
  goes through the same checks as any other change (project, the plugin's
  data directory or a tab the plugin opened).
- **What the reviewer sees:** the file with every line removed, as one
  `Delete` hunk, marked as a deletion in the file list. A missing file is
  invalid, so a deletion never shows as an empty diff.
- **Open buffers:** if the file is open with unsaved changes, the change is
  refused (the user's edits would be lost); `version` works as for edits.
- **Applying:** when the user accepts the hunk, Ruvi moves the file to the
  OS trash through the file tree's `TrashBackend` (the same as `d` in the
  file tree), never a plain unlink, and closes an open buffer for it. A
  rejected or pending hunk leaves the file alone.
- **`review/resolved`:** the applied entry for the file carries
  `deleted: true`.
- `plugin-api.md` and `:help` document the field in the change that adds
  it.

## Rationale

One optional field covers the missing case without a new method, and the
review stays the one place where agent changes reach the user's files.
Going through the trash keeps a deletion recoverable, as it is from the
file tree. Refusing a file with unsaved edits follows the rule that a
review never discards user work.

## Alternatives rejected

- **No deletion; plugins list such files for `git merge`:** the user leaves
  the review for part of the same change.
- **An empty file stands for a deletion:** an empty file is a valid result
  of its own (an emptied `__init__.py`, a cleared fixture), so it cannot
  mean "delete".
- **A separate `review/delete` method:** splits one change across two
  reviews and two resolutions.
- **Plain `fs::remove_file`:** not recoverable, unlike every other delete
  in Ruvi.
