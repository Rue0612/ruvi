# 0117. A timeline has folders

Accepted, 2026-12-30 (Rue). Adds to [0116](./0116-one-flow-seen-three-ways.md).

**Decision:** a plugin can put folders over its timeline, such as the versions of a project and its decisions. They stay on screen in one row, and the timeline shows the cards of the open one.
- **Folders are ordinary nodes** that the flow lists in `folders`; a card names its own with `folder`. So a folder can be selected, clicked and updated as any card. They show only on the timeline.
- **The open folder is the one the user is on,** or the one of the card they are on. There is no other state, so a folder can't be open while the user is in another.
- **What is left to do is what shows.** An open folder shows the cards that have a stage, and only counts the others. When none has one, it lists them all, one row each: a version that is done, or decisions.
- **A card stands to the right of those it waits for,** also inside one stage. So two stages are enough, such as `Now` and `After`, and the arrows give the order.
- **A line joins two folders only if an edge does.** Versions follow one another; decisions are no step, so their folder stands apart.
- **Cards go into their folder and come out of it** when another one opens, as they do for a team.

**Why:** with every version on one timeline, what comes next was lost among what comes much later, and nothing said how much of each version was left.

**Rejected:**
- All versions one after the other on a long timeline: most of it is off the screen.
- Folders that open in place, as in the file tree: the columns under them would move each time.
- A stage for each step (`Now`, `Next`, `Then`): the words don't say how they differ, and the arrows already do.
- Folders as a kind of their own in the protocol: they would need titles, lines, styles and updates again.
