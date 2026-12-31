# 0132. What is behind a box fades toward its background

Accepted, 2026-12-30. Adds to [0099](./0099-one-look-for-every-box.md).

**Decision:** when a box takes the keyboard, every text behind it moves 34% toward the background of its own cell. Backgrounds stay.
- **On a dark theme** this is about what terminals already did, so the built-in themes hardly change.
- **On a light theme** the text gets lighter. Before, it got darker.
- **The terminal still makes the text faint** where Ruvi can't know a color: over the terminal's own background, as in a transparent theme, with a color of the terminal's palette, and without colors (`NO_COLOR`).

**Why:** Ruvi asked the terminal for faint text. Terminals answer in their own ways, and Alacritty multiplies the color by 0.66, which on a light background makes the text behind the box the strongest on the screen.

**Rejected:**
- A theme key for how far: nobody needs another amount yet.
- Moving the backgrounds too: the box stands out enough, and the screen behind keeps its shape.
