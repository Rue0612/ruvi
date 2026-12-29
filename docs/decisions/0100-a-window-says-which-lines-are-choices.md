# 0100. A window says which lines are choices

Accepted, 2026-12-29

**Decision:** a list view may name the lines its cursor stops on (`selectable`). Without it, every line. A left click on such a line moves the cursor there and presses the view's `<CR>` key, if it has one, as a click in the picker does.

**Why:** only the plugin knows which of its lines are choices. Older plugins and older Ruvi versions keep working.

**Rejected:**
- Ruvi guesses from empty lines and colors: it is wrong as soon as a choice is gray or a note is not.
