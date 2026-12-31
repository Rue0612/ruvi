# 0111. A plugin can act on a whole map

Accepted, 2026-12-29 (Rue). Adds to [0031](./0031-review-code-and-map-views.md).

**Decision:** a flow with a `tree` map can have `actions` of its own, each with a label, fewer words for the bar (`hint`) and a key.
- **Where:** the bar under the map and the right-click menu. The key runs from any node.
- **Not over code:** while a node's code is on screen, the letters are Vim's.
- **The user's keys win.** An action that asks for a key of `[keymaps.map]`, or for one that another action already has, is only in the menu.
- **The plugin is told no node,** since the action isn't about one.
- **What is running** is said by the plugin, by sending the list again with another `hint`.

**Why:** the harness had "Test the tests" as a node of the review's map. A node reads as part of the change, and its key worked only on its step card, in another tab.

**Rejected:**
- A node for each action: it is not a change to review.
- The first node's actions stand for the map's: they would only be found on that node.
- The same for a map of cards: each card already has a menu and keys, and a letter would mean two things.
- An action that asks for a line of text: nothing needs it yet.
