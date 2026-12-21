# 0031. Review code and map views, editable review, harness keys

- Status: accepted
- Decided by: Rue, 2026-12-19/20 (design reviewed together in the
  ruvi-harness walkthrough work; the map layout was left to Claude at
  Rue's request; merging this record accepts the details)

## Context

ruvi-harness turns each agent turn into a review (`review/propose`) and a
walkthrough of it (`ui/flow`, decisions 0013 and 0018): one node per
changed symbol, grouped and ordered, with on-demand explanations and
questions answered by the author agent. Rue wants to read that walkthrough
two ways:

1. **Code:** the review diff with the walkthrough's nodes attached to lines
   as comments, like comments in a shared document.
2. **Mind map:** the same nodes as a map, each with the code it points at.

A question asked on a node opens a branch from it. Three things in Ruvi
stand in the way today:

- The review grabs the whole keyboard while it is open, and its keys (`a`,
  `r`, `A`, `R`, `v`, `<CR>`, `q`) are hardcoded in
  `external_plugins/review_keys.rs`, so the user cannot edit code during a
  review and cannot remap them.
- `ui/flow` draws node cards (title and body) as steps or a map with fixed
  placement; it has no comment margin and does not show code inside a node.
- Nothing lets the model that explains a node suggest how to look at it.

## Decision

### One data model, two views

The flow stays the source of truth. A question on a node and its answer
are ordinary child nodes of that node, added with `ui/flow/update` (upsert
node and edge), as `docs/harness-review-guide.md` §5 already describes. No
new protocol field carries comments or branches.

- The **code view** renders a flow whose nodes target the open review:
  each node becomes a comment on the lines its target resolves to
  (decision 0028), and its child nodes render as replies under it.
- The **map view** renders the same flow as a map: the branch is drawn as
  child nodes.
- `m` style toggles (keys below) switch between map, code and
  "recommended"; the default is recommended.

### Code view

- **Areas:** header (review title, file tabs, comment counter), code (the
  diff with hunk marks and line numbers), marker column (a numbered `◆` on
  the line of each node, always in one column, so long lines are cut or
  wrapped before it and never push the comment), margin (comments),
  footer (keys).
- **Layouts:** where it fits, side-by-side diff and margin (about 200
  columns); narrower, inline diff and margin (about 100 columns). Only the
  active comment is open in full; the others take one line.
- **Without room for the margin**, a comment cycles between three modes:
  below its line, floating card, minimized (only the `◆`).
- **Default comment mode: automatic** (margin when it fits, else below the
  line), a `config.toml` option.
- **The code stays editable during the review.** The review no longer
  takes the whole keyboard: normal editing works in the review's buffers,
  and the review's own actions move to keys under `<leader>h` (below).
  Hunks follow the user's edits, like any other range in a buffer.

### Recommended view

With an explanation, the explaining model may return a view hint: a layout
(side by side or inline) and a line range to focus, using the fields of
decision 0028. Ruvi folds the lines outside the range. No code travels in
the hint.

- The hint is untrusted model output: Ruvi accepts it only for the same
  review and file as the node, never to open another file, and only inside
  the limits of 0028.
- Each toggle has a "recommended" position that follows the hint. A manual
  choice holds until the user returns to "recommended".

### Map view

- A free 2D map with no fixed direction. It opens showing the whole map
  (titles only).
- **Layout:** a radial tidy tree (Reingold–Tilford, in Buchheim, Jünger
  and Leipert's linear-time form of Walker's algorithm) rooted at the
  summary node, so it has no fixed direction. It is computed by Ruvi with
  no model call, is deterministic (the same flow opens the same way every
  time) and runs again on every change, so the map never gets messy and a
  new node moves only its neighbors. Links that are not part of the tree
  ("used by" between symbols) are drawn as curves over it. Chosen by
  Claude at Rue's request, 2026-12-20.
- Three zoom levels: whole map, chosen part (the node and its neighbors
  grow; sizes follow the space), node (below).
- Entering a node keeps what its target calls for, derived by Ruvi from the
  target: an architecture node (summary or group, target `none`) keeps the
  nearby map and dims the rest; a code node (`review` or `buffer` target)
  opens the code view on its whole file, with the node's lines highlighted
  and its comment in the margin. There the user moves and edits as in any
  buffer, goes to the next or previous node, and `-` returns to the map
  (as in JetBrains' review mode and VS Code CodeTour).
- Each node shows the diff of the lines its target points to, drawn by
  Ruvi from the open review. Plugins never send code to draw. The
  explanation sits beside the node.
- At the middle zoom a node shows at most a set number of code lines
  (`config.toml`, default 8; `0` shows none), with "N more lines" below
  when it is cut.

### Questions

A question waits until the author agent's current turn ends, and can be
cancelled while it waits (ruvi-harness `review/explain_cancel`).

### A rejection carries its reason

Rejecting asks for the reason first: `<leader>hrh` and `<leader>hrf` open an
input and reject only once it holds text. A hunk's reason covers that hunk;
a file's covers every hunk of the file. The reason stays on the node and
goes to the author agent with the next message the user sends it. Nothing
runs by itself: a rejection never starts an agent turn.

**How the reason reaches the plugin** (Rue, 2026-12-21: "No fim da
revisão"): in `review/resolved`. Each file of `applied` gains an optional
`rejectionReasons` list, one entry per rejected hunk that has a reason:
`{ "baseLine": 4, "baseLines": 2, "reason": "..." }`, where `baseLine` is
the hunk's first line (1-based) in the file before the change and
`baseLines` how many lines of it the hunk replaces (`0` when it only adds
lines). Old plugins ignore the field; a cancelled review sends none. The
plugin keeps the reasons and puts them in front of the user's next
message to the agent. Rejected: a `ui/flow/action` on the hunk's map node,
which works only when the hunk has a node.

- The input is the command line: the reject keys open it on
  `:ReviewRejectHunk ` or `:ReviewRejectFile `, the same way `grn` opens
  `:LspRename`. Both commands can be typed directly too.
- The reason is the user's text going to the agent of that review only. It
  is cleaned before it is kept: control characters dropped, blank ends
  trimmed, cut at 1000 characters. A blank reason rejects nothing.
- A reason belongs to the hunk's base lines, so it survives edits of the
  proposal that keep the hunk and goes away with an accept or with an edit
  that changes the hunk.

### Keys

Every key below lives in `config.toml` `[keymaps]` and in `:help`, and
reads as an English sentence: who, then verb, then object, like `vi"`.

| Action | Default | Reads as |
| --- | --- | --- |
| Next / previous hunk | `]c` / `[c` | next / previous change |
| Next / previous comment | `]n` / `[n`, and `<S-Right>` / `<S-Left>` in the review's code view | next / previous node |
| Accept / reject hunk | `<leader>hah` / `<leader>hrh` | harness accept hunk / reject hunk |
| Accept / reject file | `<leader>haf` / `<leader>hrf` | harness accept file / reject file |
| Ask on the node | `<leader>hc` | harness comment |
| Cancel a question still queued | `<leader>hd` | harness drop |
| Explain the node | `<leader>hx` | harness explain |
| Ask for a change | `<leader>he` | harness edit |
| Diff view (side by side, inline, recommended) | `<leader>htv`, then `v` repeats | harness toggle view |
| Map or code (map, code, recommended) | `<leader>htm`, then `m` repeats | harness toggle map |
| Comment mode | `<leader>htc`, then `c` repeats | harness toggle comment |
| Apply what was accepted | `<leader>hf` | harness finish |
| Cancel the review | `<leader>hq` | harness quit |

- `<leader>h` becomes the which-key group "harness". Git hunk actions move
  to `<leader>g`.
- `<leader>haf` asks for confirmation (the standard choice dialog) when the
  file still has hunks the user has not opened, so code the user never saw
  cannot be accepted in bulk. `<leader>hrf` does not ask.
- **Repeat mode:** after a toggle, pressing its last key again moves to the
  next position (precedent: `<S-Tab>` in decision 0004). It ends on
  `<Esc>`, on another key (which then runs as usual) or after an idle
  time. The status line shows the positions while it lasts.

Map keys (the map is not editable text, so short keys are fine):

| Action | Default |
| --- | --- |
| Jump to the nearest node in a direction | `h` `j` `k` `l`, arrows |
| Pan the view | `zh` `zj` `zk` `zl`, `Shift` + arrows |
| Zoom in / out | `zi` / `zo` |
| Enter a node / up one level | `<CR>` / `-` |
| Whole map | `gg` |

### New `config.toml` options

- Margin width threshold: 90 columns. Below it the margin hides and the
  comment mode applies.
- Default comment mode: `automatic`.
- Repeat-mode idle timeout: 2 s.
- Code lines a map node shows at the middle zoom: 8 (`0` for none).
- Every key above, under `[keymaps]`.

## Rationale

One flow behind both views keeps comments, branches and the map in step
without a second protocol, and plugins keep sending only pointers (0013,
0018). Moving the review's actions under `<leader>h` frees the keyboard so
review code can be edited, and makes every action remappable like the rest
of Ruvi. Drawing code inside map nodes from the open review keeps code out
of plugin messages. Treating the view hint as untrusted and limiting it to
the node's own review and file means a model answer can change how the
user looks at a change, never what they see.

## Alternatives rejected

- **Comments as a new protocol object:** a second model beside the flow,
  kept in step by every plugin.
- **Switching between code and comment full screen when the margin does
  not fit:** loses the code while reading the comment.
- **One-letter review keys** (`a`, `r`, `v` as today): they block editing
  code during the review.
- **`?` or Portuguese mnemonics for the keys:** keys read as English
  sentences across Ruvi.
- **A map with a fixed direction:** a free map uses the space better and
  keeps related nodes close.
- **Plugins sending code for map nodes:** puts repository text in plugin
  messages; Ruvi already has it from the review.
