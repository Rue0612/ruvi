# 0061. A review is answered on its map

Accepted, 2026-12-27

**Decision:**
- Opening a review that has a map shows the map, whatever its size. `<CR>` starts at the first change that waits.
- While a node's code shows, `y` accepts the changes that node is about and goes to the next one. `n` rejects them, with a reason. After the last answer, Ruvi asks whether to apply, and still names the files that can run by themselves (0038).
- **A yes counts only for code that was drawn on the screen,** all of it, for `question_delay`. If a part wasn't, `y` scrolls to it. The changed text itself is the key: once it changes, it has to be read again.
- **Ruvi, not the plugin, decides what is asked.** A change that no node is about goes to a node Ruvi makes, in the group `Not on the map`. Its ids start with `ruvi:`, which plugins can't use.
- A change that several nodes are about needs a yes on each. The last one asks about the whole change, so the lines between them are asked about too.
- The map closes with its review.
- Finishing by a key also asks while a change has no answer, and says how many (added 2026-12-30). The review ends for those changes too, and there is no way back to it.

**Why:** accepting one change took `<leader>hah`, and a review with 3 files and 6 changes took 39 keys. The map already shows the changes in reading order, with the explanation on the code. One key is safe because it can't accept what wasn't shown.

**Rejected:**
- Accept a node from the map, without its code: a yes to a title.
- Trust the plugin to list every change: one left out would be applied unseen, or never asked about.
- Count a change as read once its first line shows: the rest can be below the edge.
- Apply after the last yes without asking: one key too many would change your files.
