# 0042. One map, two layouts

Accepted, 2026-12-24. Adds to [0018](./0018-interactive-flow-map-layers.md) and [0031](./0031-review-code-and-map-views.md).

**Decision:** `ui/flow` is Ruvi's only map. Optional fields, so old plugins keep working:
- **`layout`:** `tree` is the map of a review, unchanged. `around` puts each hub (a node no edge reaches) in the middle and its nodes around it, as cards.
- **`card` on a node:** the name of its kind, a border, a status and up to four lines. The border tells one kind from another: double, rounded, dashed, square, a filled card with none, or a folder (a tab over a tinted body). A line can hold a progress bar and text at its right end.
- **Several hubs:** each has a column on the whole map, and a map of its own. `<CR>` goes in; `-`, `gg` or moving past the edge goes out.
- **Maps inside maps:** a card may name the map it is on, its place there and the map it opens. The plugin sends every map at once, so `<CR>` never waits, and later only what changes. The same map can open from several cards, such as a goal two teams share; `-` goes back the way the user came. Without these fields, the edges place the cards as before.
- **A card with a place never moves** while it exists, so the user learns where things are. Only the plugin knows a card before it is on screen, so it picks the place.
- **From afar**, `zo` makes the cards narrower so five columns fit, and no card changes place. A line that needs the user is never the one left out. Each side of the screen says how many cards are off it.
- **A card linked to the hub only through others** is as wide as the rest while the whole map fits the view that way, each card at least 24 cells wide. Otherwise its column is narrow, so the hub and its own cards keep their text.
- **Depth:** the whole map shows as faint shapes behind a hub's own map, with the hub in the same place. A `muted` card is fainter than the others. A link with a style is thick, and goes over the plain ones it shares a line with.
- **`<CR>` runs a card's first action.** An action may have a letter or digit as its key, but never one the map uses.
- **`a` opens a card's menu:** every action with its key, next to the card. It keeps the lines it opened with, so an update never puts another action under the user's key. When the keys don't fit in the last row, `a` stands for them there. A heading can part the actions, such as those of an agent from those of its goal.
- **An action that asks for text** opens a text box beside its card, with the editing keys of a chat. It belongs to the card and action it opened for, so an update never sends the text somewhere else.
- **`q` goes back** in both layouts: it closes a map of cards, and goes from a review's map to its code.
- An `around` map lives only in its tab: it has no step card and never takes the place of one. `ui/flow/focus` goes to that tab.
- **`tab/focus` goes to a tab the plugin opened,** so opening an agent leads to its open chat, not to a second, empty one.

**Why:** the agents' map needs a project in the middle, not a tree. With one map, keys, colors, clicks and scrolling work the same in both.

**Rejected:**
- A second kind of map with its own message: two interfaces to keep alike.
- The tree for agents: with many, it is one long column.
- The plugin draws it: each plugin would rebuild moving, scrolling and colors.
- Asking the plugin for a map when the user opens it: `<CR>` would wait, and a plan can start while nobody looks.
- A second ring all around the hub: the links to it would run behind cards. More nodes go above and below, in the side columns.

## Links on a diagonal

A link between two cards on a diagonal has one corner: out of the top or bottom of one and into the side of the other, the folder if one of them is. A card in the way keeps the path with two corners in the gap. Where a link meets a light or double border, the border reaches out to it (`┸`, `┥`, `╧`), so no gap shows.
A link with a style between two cards beside the middle never runs behind a card or along another card's link: when the usual path would, it goes round through the gaps, or through a free lane of four cells that the outer map keeps around its cards. A link that can't do that without crossing another card's, or only by a way more than half as long again as the straight one and `map_line_detour` columns (30) more, is left out; it shows while the cursor is on one of its two cards (Rue chose this over drawing every line). A card's side takes lines on up to three rows. The cards with a link left out or far round are drawn first in up to three more tries, and the try with the fewest links left out, then the shortest lines, stays.
