# 0154. A window says when its text was read

Accepted, 2027-01-01. Rue chose that a page of a plan counts as read only after all of it was on the screen. The name of the field and the details below are the author's choices and can still change. Adds to [0142](./0142-a-list-can-have-cards-that-are-read-first.md).

**Decision:** a plugin's view that is only a text gets an optional field, `page`: the plugin's name for that text.
- **`ui/key` and `ui/closed` send the name back as `read`** once the user could read all of the text: every row was drawn, the last one `question_delay` ago, with nothing over the window. That is the rule of a card with `reads`.
- **Another text or another name starts again.**
- **A list or a view with a field can't have it.** Cards already have their own rule.

**Why:** a plugin isn't told what was drawn, so the harness had to count a page of a plan as read when it opened it. The name matters because a key can be on its way while the plugin turns the page.

**Limits:** an older Ruvi ignores `page` and never sends `read`, so nothing counts as read there. Ruvi knows that a row was drawn, not that someone read it. When the plugin closes the window itself, it doesn't hear about the last page.

**Rejected:**
- A message of its own at the moment the text was read: Ruvi would have to wake up for it while nothing happens, and the plugin needs the answer only when the user goes on.
- A key that does nothing until the page was read: turning pages to look for one would be a fight.
- Telling the plugin which rows show: every plugin would write the rule again.
