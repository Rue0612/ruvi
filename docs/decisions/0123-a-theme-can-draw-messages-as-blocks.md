# 0123. A theme can draw the messages of diagnostics as blocks

Accepted, 2026-12-30. Rue picked the look, and that each theme chooses, from pictures of the real screens.

**Decision:**
- **The theme chooses.** With `diagnostic_blocks = true` in its file, the message of a diagnostic is on a flat block: a solid fill, with a blank at each side, after a line and under it. The themes that exist keep plain text.
- **`diagnostic_style` in `config.toml` wins over the theme:** `"blocks"` or `"text"`. The default, `"theme"`, leaves it to the theme.
- **A theme needs to set no color for it.** The fill is `diagnostic_*_fg`. The text is the one of `fg`, `bg` and `statusline_mode_fg` that reads best on it. If none reaches 4.5:1, it moves toward black or white until it does.
- **`diagnostic_*_block_bg` sets another fill.** A theme that sets `diagnostic_*_fg` and no block doesn't keep the block of its parent.
- **No block without colors** (`NO_COLOR`): the letter before the message says the severity.

**Why:** a color that is hard to read as thin text, such as a dark red on a dark background, works as a fill. In a theme of pastel colors four bright fills are too heavy.

**Rejected:**
- Blocks in every theme: too heavy in Catppuccin.
- `diagnostic_*_bg` as the fill: older themes set it to a dark tint, so their blocks would not be solid.
- A key for the text of each block: the text that reads best follows from the fill, and a wrong one would be unreadable.
