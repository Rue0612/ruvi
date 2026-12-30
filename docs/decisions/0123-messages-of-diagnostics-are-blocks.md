# 0123. Messages of diagnostics are flat blocks

Accepted, 2026-12-30. Rue picked the look from a drawing.

**Decision:**
- **The message of a diagnostic is on a flat block:** a solid fill in the severity's color, with a blank at each side. It is on in every theme, for messages after a line and under it.
- **`diagnostic_blocks = false` brings back plain text.**
- **A theme that sets nothing new gets a block from its own colors.** The fill is `diagnostic_*_fg`. The text is the one of `fg`, `bg` and `statusline_mode_fg` that reads best on it. If none reaches 4.5:1, it moves toward black or white until it does.
- **`diagnostic_*_block_bg` sets another fill.** A theme that sets `diagnostic_*_fg` and no block doesn't keep the block of its parent.
- **No block without colors** (`NO_COLOR`): the letter before the message says the severity.

**Why:** a color that is hard to read as thin text, such as a dark red on a dark background, works as a fill. The message also stands apart from the code.

**Rejected:**
- `diagnostic_*_bg` as the fill: older themes set it to a dark tint, so their blocks would not be solid.
- A key for the text of each block: the text that reads best follows from the fill, and a wrong one would be unreadable.
