# 0116. One flow, seen three ways

Accepted, 2026-12-30 (Rue). Changes [0107](./0107-a-map-can-be-a-board.md) and adds to [0042](./0042-one-map-two-layouts.md).

**Decision:** a map of cards can be seen as a map, a board and a timeline. All three show the same cards, which the plugin sends once.
- **`<Tab>` goes to the next view,** `<S-Tab>` to the one before, and the selected card stays selected. They already meant "the next filter", which a map of cards doesn't have. `b` and `map.board` are gone, so a plugin's card may use `b` again.
- **`m` goes between the project and the chat** from any view. In 0107 it went from the board to the map first, so the same key did two things.
- **Timeline:** `stages` are its columns, as `columns` are the board's, and a card's `stage` says its own. A card's `after` lists the ones that have to end first, which Ruvi draws as arrows.
- **A board or timeline keeps the map the user is in:** inside a team it shows only that team's cards, and `-` goes out as on the map. 0107 had no levels on a board.
- **The first line** is the way to this map, what waits for the user, and the names of the views. `mapName` lets a plugin call the map what it shows, such as `Teams`.
- **`▲ 2 needs you`** counts every card with `waits`, also on other maps, and is hidden at zero. `<C-n>` goes to the next one, into another map if it is there.
- **The cards move to their new places** when the view or the map changes, to guide the eye. A card that shows nowhere on the other side goes into the card that holds it, or comes out of it. On the way a card is only its box and its title, since its text can differ between views. It takes `map_transition_duration` (300 ms), apart from the glide of the view since each card goes its own way (Rue, 2026-12-30). `map_smooth_scroll = false` turns both off.

**Why:** teams, states and order are three questions about the same work. With three screens, the user would have to find the same card again in each.

**Rejected:**
- A key for each view: three keys to learn and to keep free on every card.
- Counting the `warn` cards as waiting: a color can mean something else, and a folder of a team that needs the user would count twice.
- Counting what `ui/pending` lists: those are items, not cards, so there would be no card to go to.
- Fading from one view to the other: it hides where each card went.
- Arrows on the board: its columns are states, so an arrow could point backwards.
