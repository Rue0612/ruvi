# 0031. Review code and map views, editable review, harness keys

Accepted, 2026-12-20. Map changed 2026-12-22 and 2026-12-23. Answering on the map: 0061.

## Data

- The flow is the only source. Questions and answers are child nodes, added with `ui/flow/update`. The code view shows nodes as comments; the map shows them as nodes.
- Plugins send pointers, never code. Ruvi draws the code from the open review.

## Code view

- Parts: header, code, a column with a numbered `◆` per node, margin with comments, footer with keys.
- The review can be edited like any buffer, and hunks follow the edits. Its keys live under `<leader>h`.
- Side by side needs about 200 columns, inline about 100. Under 90 the margin hides, and comments show below the line, floating or minimized. The default is automatic.
- Only the active comment is open in full.
- **Recommended view:** the model that explains can suggest a layout and a line range. Ruvi folds the rest. The hint is untrusted: it works only for that node's review and file. A manual choice holds until the user goes back to "recommended".

## Map

- It has its own tab. `<leader>htm` switches between map and code, and so does `m` inside the map tab, where it replaces "set mark", also while editing. Both are in `[keymaps]`.
- A flow's step card shows only in its review's tab, beside the code.
- Layout: a left-to-right tidy tree (Reingold–Tilford), with no model call and always the same result. A growing node moves its neighbors as little as possible.
- Zoom: `gg` shows everything, titles only, with links. Further out, groups collapse into one node with a count. `zz` frames the selected node. In between, nodes show up to 8 lines of code (configurable, `0` for none).
- A node is a box with a solid left line, with a row between boxes. Its second line says what changed, in the color of that kind of change, and a group counts what it holds. Only the selected box grows, to fit its explanation. `gg` shows titles only. (Amended on 2026-12-27: the first build opened on titles, with no second line.) The line on the left is gray for a node that only explains, so a color there means something.
- A code node shows its whole file with the lines highlighted. The explanation is a box in the same style above them, starting at their first column and up to `textwidth` wide. Arrows and `hjkl` keep moving on the map until `<leader>htm` or `m`.
- Only architecture nodes show the map beside the text or code.
- Entering a group opens its own map, with a breadcrumb trail. Full-screen code shows a minimap of the level or of the whole map, at the bottom right, up to a third of the window each way. `<leader>hto` switches, and `o` too while browsing.
- A group's box can read `Tests · 5/6 Red→Green`. Ruvi counts and picks the color from the nodes; the plugin only gives the label, so it can't show a false number.
- Arrows move by position. `]n` and `[n` follow the recommended order.

## Questions and rejections

- A question waits for the agent's turn to end, and can be cancelled while it waits.
- Rejecting asks for a reason first, on the command line. A blank one rejects nothing. It is cleaned and cut at 1000 characters.
- `review/resolved` carries the reasons in `rejectionReasons`. They go to the agent with the user's next message, and never start a turn.

## Keys

All in `[keymaps]`. Each reads as an English sentence.

| Action | Key |
| --- | --- |
| Next, previous change | `]c`, `[c` |
| Next, previous node | `]n`, `[n`, `<S-Right>`, `<S-Left>` |
| Accept hunk, file | `<leader>hah`, `<leader>haf` |
| Reject hunk, file | `<leader>hrh`, `<leader>hrf` |
| Comment, drop a queued question | `<leader>hc`, `<leader>hd` |
| Explain, ask for an edit | `<leader>hx`, `<leader>he` |
| Toggle view, map, overview, comment | `<leader>htv`, `<leader>htm`, `<leader>hto`, `<leader>htc` |
| Finish, quit | `<leader>hf`, `<leader>hq` |
| Map: select, pan, zoom | `hjkl` or arrows, `z` + `hjkl` or Shift + arrows, `zi` `zo` |
| Map: enter, up, whole, frame | `<CR>`, `-`, `gg`, `zz` |

- After a toggle, its last key repeats it until `<Esc>`, another key or 2 seconds.
- `<leader>haf` asks first when some hunks were never opened.
- Git keys move to `<leader>g`.

## Options

`default_minimap` (`"current_level"` or `"whole_map"`), `max_minimaps` (1), `textwidth` (80), margin threshold (90 columns), comment mode (automatic), repeat time (2 s), and code lines per node (8).

## Why

One flow keeps comments and map in step. The explanation sits next to its code, so the eye doesn't jump. A stable layout matters because people find code by its position. A model can change how a change is shown, never what is shown.

## Rejected

- Comments as a new protocol object: a second model to keep in step.
- Full-screen switch between code and comment: loses the code while reading.
- One-letter review keys: they block editing. On the map the code is read-only until `m`, so `y` and `n` are safe there (0061).
- `?` or non-English mnemonics: keys are English sentences.
- The map as a popup, a radial layout, or code always beside the map.
- A second key back to the map: `-` is a motion inside code.
- The step card in every tab, or no step card until the margin comments exist.
- The minimap at the top right: covers the start of the file. A quarter of the window: cuts the titles.
- A group's whole text written by the plugin, or a generic one by Ruvi.
- A centered explanation box: the eye reads from the same column.
- `<leader>htM`: too close to `<leader>htm`.
- `minimap`, `minimap_start`, `minimap_scope` or a `[minimap]` table as names.
- A width option only for the box: `textwidth` serves other features too.
- Sending a rejection as a flow action: works only when the hunk has a node.
