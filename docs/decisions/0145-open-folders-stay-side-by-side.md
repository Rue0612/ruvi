# 0145. Several open folders stay on one map

Accepted, 2026-12-31. Rue approved the field, and asked for both layouts, with an option to choose. What is marked (Claude) was chosen while building it and can still change.

**Decision:**
- **`mapFolders`** in `ui/flow/open` and `ui/flow/update` lists the `open-folder` cards ([0140](0140-a-map-can-be-an-open-folder.md)) that stay on the screen together, such as the projects that are open. One shows its cards; the others are closed.
- **The user chooses where the closed ones stand:** `map_folders_layout`, `"tabs"` over the open one or `"side"` in a column beside it. Tabs are the default (Claude): they leave the cards all of the width, and never change places.
- **The list has the open folders themselves** (Claude), not a closed card for each. Ruvi draws both from one card, so the two never disagree, and the user's own project keeps its map when another one opens or closes.
- **A folder in the list can always be selected** (Claude), also with no actions: it is the way to the others. `k` from the first row, or `-` from any card, goes there; `h` and `l` then open the one before or after, and `j` or `<CR>` goes in.
- **In the column, the first folder opens at the left and any other at the right** (Claude), so what closes and what opens cross once.
- **A tab leaves out a text that has no room** (Claude), instead of cutting it: `3 teams  ▲ 3` and not `3 teams  ▲ 3 ne…`.
- **Under 80 columns there are always tabs** (Claude): a column would leave the open folder one card wide.
- **A map opened inside one of them fills the tab.** The first line says the way to it.
- **The cards go into the folder they belong to and come out of theirs,** as in [0116](0116-one-flow-seen-three-ways.md).

**Why:** a hub with a line to each project shows no team of any of them, and a map for each project hides that the others wait. Here one project has the screen, and the others still say what they need.

**Cost:** an older Ruvi ignores the field and shows only the outer map. Nothing stands outside the folders: a card that belongs to two projects has no place of its own, only a folder of its own.

**Rejected:**
- `folders`, which a timeline has ([0117](0117-a-timeline-has-folders.md)): the same flow may need both, for its versions and for its projects.
- Every project open at once: at 100 columns, each would have room for one card.
