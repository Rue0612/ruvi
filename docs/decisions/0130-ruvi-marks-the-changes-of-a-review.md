# 0130. Ruvi marks on the map how each change was answered, and which can run

Accepted, 2026-12-30. Rue picked the look from drawings of the review map. That a closed group takes the mark, the names of the keys, and the marks in the built-in themes are the coordinator's or made while building, and can still change.

**Decision:**
- **A change on the map of a review says how it was answered:** `✓ accepted` or `✗ rejected`, with a rejected title crossed out. A box about several changes is rejected when one of them was, and accepted when all are. When two boxes are about one change, the one that got its yes says accepted while the other waits.
- **`▲ can run` is on a change that has no answer yet, in a file that can run once it is accepted.** Ruvi decides it with the list it asks from before a review is applied ([0038](0038-ask-before-applying-what-runs.md)). A plugin can't set, move or remove a mark. A manifest that waits counts both as it is and as it is proposed.
- **What can run is never out of sight in a closed group:** the group takes the mark.
- **From afar, and on the corner map,** a mark is its sign alone, after the title.
- **With `map_blocks` ([0129](0129-a-strong-color-on-a-map-needs-you.md)),** a change that can run and waits is one whole block, and an answer is a small block in its box, also on the selected one: `map_waiting_bg`, `map_accepted_bg`, `map_rejected_bg`. Other themes write the same words in the colors `warn`, `ok` and `error`.
- **The bar of a box takes the style of its card,** when the plugin gives it one, so that it says what kind of change it is. With `map_blocks`, the bar of the selected box is in `map_waiting_bg` while it can run and waits, since its block hides that fill.
- **The kind of a change has the color of its bar** with `map_blocks`, the one text of a calm box with a color, which changes 0129 for reviews: the muted text of a box takes the style of its card, made darker or lighter until it reads, as the letters of a match ([0126](0126-a-search-keeps-the-color-of-the-code.md)). An answered change keeps muted text, and one that waits keeps the text of its block. The color of a warning never paints a text: dark enough for a light block, yellow turns brown.

The marks only show. What a yes applies, and what Ruvi asks before that, is the same as before.

**Why:** the map showed only a count of the answers, so finding what was left meant opening each change. What runs by itself is what most needs a look before a yes, and only Ruvi's own list can say so without trusting the plugin.

**Rejected:**
- Marking `no test` in the same color: at the start of a review it filled the map.
- A mark that the plugin sends: it could leave out a file that runs.
- Reading the manifests again on each frame: they are read when an answer, an edit or the plugin changes something.
