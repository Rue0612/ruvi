# 0028. Review targets by line

Accepted, 2026-12-18. Built for flows on 2026-12-27; `review/focus` still takes only a file and a hunk.

**Decision:** a flow's `review` target and `review/focus` get optional `line`, `endLine` (0-based, inclusive) and `side` (`"new"` by default, or `"old"`).
- Ruvi picks the first hunk of `file` that overlaps those lines on that side. A hunk with no lines on that side counts as the line where it sits.
- With no overlap, it opens the file at `line`. That is not an error.
- `line` with `hunk`, `line` without `file`, or `endLine` before `line` fails with `-32602`.
- The logic lives in `ruvi-core::review`, so every frontend shares it.

**Why:** the plugin knows lines and only Ruvi knows its hunks, so one diff algorithm stays in one place.

**Rejected:**
- The plugin repeats Ruvi's diff: it would break silently when Ruvi changes.
- Ruvi keeps the plugin's edits as hunks: two views of one change could disagree.
- Targets by file only: the user has to search for the hunk.
- An error with no overlap: one old pointer would fail the whole flow.
