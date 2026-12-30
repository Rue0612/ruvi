# 0107. A map can be a board

Accepted, 2026-12-29 (Rue). Adds to [0042](./0042-one-map-two-layouts.md). [0116](./0116-one-flow-seen-three-ways.md) changes the keys (`<Tab>` in place of `b` and `m`) and gives a board the levels of the map.

**Decision:** `ui/flow` has a third `layout`, `columns`: a board, with the same cards, actions, menu, colors and mouse as an `around` map.
- **Columns:** the flow lists them, so an empty one shows and the order is the plugin's. A node's `group` says its column. A group that isn't listed comes last instead of hiding its cards.
- **One flow, two views:** a flow with columns and with edges or places has both. Ruvi goes between them (`b` the board, `m` the map, or a click on their names) and keeps the selected card. The plugin sends the cards once and isn't told which view is on screen.
- **`m` still means "to the map":** on a board it goes to the map, and on the map to the chat, as before.
- **`b` belongs to the map only when there is a board.** On any other map of cards it stays free, so no plugin loses a key it gave to a card.
- **No links and no levels on a board.** A card without a `group`, such as the project in the middle, is only on the map.
- **Narrow windows:** as many columns of at least 20 cells as fit are on screen. The others are named on the first line with their number of cards.
- **Headings stay** while the cards scroll, with how many cards are above and below.

**Why:** a map shows what depends on what, and a board where each thing stands. Both are about the same cards, so a second copy could only disagree with the first.

**Rejected:**
- A message of its own for boards: the cards, menus, keys and mouse would exist twice. 0042 refused that for the map.
- The plugin sends the board as another flow: each change would be sent twice, and going between them would wait for the plugin.
- The columns taken from the groups in use: an empty column would come and go.
- `b` as a key of every map: it could take a key from a card of a plugin that has no board.
