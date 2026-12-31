# 0129. On a map, a strong color means that something needs you

Accepted, 2026-12-30. Rue picked the look from drawings of the review map and of the board. The names of the keys, and that the built-in themes keep today's look, are the coordinator's choices and can still change.

**Decision:**
- **`map_blocks = true` in a theme** draws maps, boards, timelines and the boxes of a review as flat blocks. A card is calm: plain and muted text on `map_node_bg`. Its color is only in the bar at its left, half a cell wide.
- **A card that waits for the user is one whole block** in `map_waiting_bg`, or `plugin_warn_fg` without it. So is the count of them on the first line. Its bar has the same color, with a gap of the map's background between it and the block, as on the selected card (Rue, 2026-12-31: a bar that is one piece with the block isn't seen). Nothing else fills a card with a strong color.
- **The selected card is one whole block** in `map_selected_bg`, with all its text in `map_selected_fg`. This wins over the block of a card that waits: its bar still says that it waits, and so do its mark and its word.
- **What warns inside a calm card is bold,** not colored: it isn't yet something to answer. A mark such as `●` looks the same in the key that goes to the next one.
- **The heading of a column is a tab** in the color of the column, with a line under the rest of it.
- **The text on a block is the theme's color that reads best on it,** as in [0123](0123-a-theme-can-draw-messages-as-blocks.md).
- **Without `map_blocks` nothing changes.** The built-in themes don't set it.

**Why:** when every card has colored text, the one that needs an answer looks like the others. With one meaning for a filled block, it is found without reading.

**Rejected:**
- Only the line with the reason filled, or cards with no box: Rue saw both and chose the whole card.
- A selected card that keeps the fill of what waits: with two strong blocks side by side, the selection was hard to see.
- Pure white for the selected card: brighter than any other text of the theme.
- A color for each kind of warning: at the start of a review, `no test` alone filled the map.
