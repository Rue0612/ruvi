# 0053. Moving around a map is Ruvi's

Accepted, 2026-12-26. Extends [0042](./0042-one-map-two-layouts.md).

**Decision:**
- **The box selected by the keys stays in the middle** of a map bigger than the view. The view stops at the map's edges, so near one the box leaves the middle. A map that fits is centered as a whole.
- **A drag on empty space moves the view freely,** also past the edges. The next move by the keys comes back to the selected box.
- **A move that is not a drag glides** there (`map_smooth_scroll`, `map_smooth_scroll_duration`). A click does not move the view.
- **A card that moves among the others glides** to its new place too, under the same options. The lines are drawn once it arrives: routing them to a card on its way would cost a search on every frame, and they would jump about.
- **All of it is in the standard map,** so every plugin's map has it with no code of its own.

**Why:** on a big map it was hard to tell that the map had moved, and where to.

**Rejected:**
- Moving the view only when the selected box leaves it: the box ends up at the border, with nothing shown beyond it.
- Always centering the box: near an edge, much of the screen is empty.
