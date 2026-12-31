# 0142. A list can have cards, and a key that answers one waits until it was read

Accepted, 2026-12-31. Rue agreed to both fields and to a window over the map. The `id` of a card and the details below are the author's choices and can still change. Adds to [0061](./0061-a-review-is-answered-on-its-map.md) and [0100](./0100-a-window-says-which-lines-are-choices.md).

**Decision:** a plugin's view that is a list gets two optional fields.
- **`cards`:** lines that are one choice. Ruvi draws the block and its bar, chooses the card whole and goes from card to card. `waits` gives the bar the color of what needs the user.
- **`reads` on a key:** the key answers the chosen card. It works only once every row of the card was drawn, the last one `question_delay` ago, with nothing over the window. Until then the plugin hears nothing, and Ruvi scrolls to what is missing.
- **What was read is lost** when the card's text changes, or when an update puts the card under the cursor in place of another. A card that only moved must stand still for `question_delay`.
- **Each card has an `id`,** which `ui/key` sends back. A line number can mean another card by the time the plugin reads it.
- **Only drawn frames count,** as for a question in a chat. Before Ruvi knows `question_delay`, no key counts.

**Why:** the harness will show all that waits for the user on one screen, with several requests to answer. Ruvi's questions already make sure that a yes is for something that was on the screen. A window had no such rule, and a plugin can't add it, because it isn't told what was drawn.

**Limits:** an older Ruvi ignores both fields and sends the key at once, so a plugin that needs the rule must require this version. Ruvi knows that a row was drawn, not that someone read it.

**Rejected:**
- The questions of a chat (`ui/confirm`): a key there answers at once, so nothing can be marked first and sent later.
- A delay in the plugin: it can't know what is below the edge of the window.
- Cards by `line` only: a request that ends while the user presses `y` would give the yes to the next one.
- A new kind of tab for the screen: a window over the map does the same with what exists.
