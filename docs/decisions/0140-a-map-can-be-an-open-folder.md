# 0140. A map can be one open folder

Accepted, 2026-12-31. Rue approved the look, from drawings of a project with teams, of one without, and of an opened team, and the three fields. What is marked (Claude) was chosen while building it and can still change.

**Decision:**
- **A card with `border: "open-folder"`** is the folder that fills the tab. The other cards of its `map` stand inside it in rows, in the order they were sent, with no lines between them.
- **A card with `border: "heading"`** is a line across that folder, such as a goal with its progress. **`under`** on a card names the heading it stands under. Without one, it comes first.
- **The folder and the headings are cards.** They have actions, wait for the user and are updated as any other. The cursor skips one that has nothing to do or to answer.
- **On a board or a timeline** they are plain cards: a folder is a way to draw a map, not a view of its own.
- **The folder can be selected** when it has actions (Claude), so that "new agent" is reachable in a project with no agents yet. `k` from the first row goes there.
- **`hjkl` never leaves a folder** (Claude), unlike on other maps, where moving past the edge goes back. Its cards fill the edges, so leaving by accident would be too easy. `-` leaves.
- **What scrolls is the whole folder** (Claude), and an empty row at the edge says how many cards are beyond it.
- **Folders can hold folders.** A project is an open folder with its teams as folder cards in it, and a team opens the same way over it.
- **A heading can open the map it is on** (Claude). On the board, a goal then leads to its agents in the team's folder. On that map there is nothing to enter, so `<CR>` runs its first action.
- **The folder grows out of the card that opens it,** as in [0116](0116-one-flow-seen-three-ways.md), and shrinks back into it.

**Why:** a hub with lines suits a few teams, but inside one the lines only repeat that every agent belongs to it, and they cost the room of the cards. Rows use all of the screen, and a heading says what the hub couldn't: which goal each agent works for.

**Cost:** Ruvi 0.5.0 and older refuse a map with a border they don't know. A plugin that sends one needs a newer Ruvi.

**Rejected:**
- A layout of its own (`layout: "rows"`): the layout is of the whole flow, and the outer map, the board and the timeline would stop being views of the same cards.
- Only the order of the cards, with no `under`: a card that comes later would land under the last heading, the wrong goal.
- `group` for the heading: it is already the column of the board.
