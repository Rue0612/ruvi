# 0028. Review targets and `review/focus` by line

- Status: accepted
- Decided by: Rue, 2026-12-18 (direction chosen in ruvi-harness
  `docs/walkthrough-design.md` §4; merging this record accepts the details)

## Context

A plugin points into an open review in two places: a `ui/flow` node's
`target` (`{ "kind": "review", "review", "file"?, "hunk"?, "layout"? }`) and
`review/focus` (`{ "review", "file"?, "hunk"?, "layout"?, "note"? }`). Both
name a hunk by its 0-based **index**.

Only Ruvi knows the indices. `review/propose` reads the file as it is now,
applies the plugin's edits and computes the hunks itself
(`ruvi-core::diff::compute_hunks`: `gix-imara-diff`, histogram,
`postprocess_lines`). A plugin that wants to say "the change to
`Store::save`" knows that symbol's lines, not which hunk Ruvi will cut
around them. ruvi-harness walkthroughs (decision 0013 flows, layered per
0018) need exactly that: one node per changed symbol, pointing at its hunk.

## Decision

Add optional line fields to both, backward compatible
(`#[serde(default)]`, like 0018):

- **Fields:** `line` (0-based), `endLine` (0-based, inclusive, defaults to
  `line`) and `side`: `"new"` (default, lines of the text after the edits)
  or `"old"` (lines of the text before them, for code the change removes).
- **Resolution:** Ruvi picks, in the selected `file`, the first hunk whose
  range on that side overlaps `[line, endLine]`. A hunk that inserts or
  deletes nothing on that side covers the single line where it sits. If no
  hunk overlaps, Ruvi focuses the file and scrolls to `line`; that is not an
  error, because a flow must open even when a node points at unchanged
  context.
- **Errors:** `line` together with `hunk` is invalid (`-32602`); `line`
  without `file` is invalid; `endLine` below `line` is invalid.
- **Where:** `FlowTarget::Review` and `ReviewFocusParams` in
  `ruvi-protocols`; resolution in `ruvi-core::review` next to `focus`, so
  every frontend shares it (0010).
- `plugin-api.md` and `:help` document the fields in the change that adds
  them.

## Rationale

The plugin already knows lines, and Ruvi already knows hunks: resolving in
Ruvi keeps one diff algorithm in one place. Optional fields keep Plugin API
v1 compatible (0013). Falling back to the file on no overlap keeps a whole
flow from failing because one pointer is off by a few lines.

## Alternatives rejected

- **The plugin recomputes Ruvi's diff:** a second copy of the algorithm
  (`gix-imara-diff` as a new dependency of each plugin) that breaks
  silently when Ruvi changes its diff or post-processing.
- **The plugin sends one edit per hunk it wants and Ruvi keeps them as
  hunks:** Ruvi would have to trust plugin-shaped hunks over its own diff,
  and two plugins' views of the same change would disagree.
- **File-level targets only:** the reviewer finds the hunk by hand, which
  defeats a walkthrough that points at code.
- **An error when nothing overlaps:** one stale pointer would fail
  `ui/flow/open` for the whole flow.
