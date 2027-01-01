# 0128. The selected row of a list can be a full block of color

Accepted, 2026-12-30. Rue picked the look from pictures of the real screens. Adds to [0099](./0099-one-look-for-every-box.md).

**Decision:** a theme that sets `dialog_selected_fg` gets a selected row that is one block of `dialog_selected_bg`.
- **One text color.** The icon, the folder part, muted text, keys, Git's marks and the signs of diagnostics all take `dialog_selected_fg`, in bold. The letters `M`, `A`, `?` and the signs still say the state.
- **Found letters keep their hue.** They are `statusline_mode_bg`, moved toward black or white until they reach 4.5:1 on the row.
- **A stripe and a gap at the left** set the block apart, in the one column where the bar is. The stripe has the row's color, and the gap shows what is behind the row. No text moves.
- **Without the key nothing changes.** The built-in themes keep their thin bar and the colors of each text. Since 2027-01-01 a text that has less than 4.5:1 on the row is moved toward black or white until it reads; bars and lines stay faint. A theme that sets only `dialog_selected_bg` doesn't keep the text color of its parent.
- **One place draws it:** `ruvi-tui/src/ui/block_row.rs`. A list asks it for the row and gets a `BlockRow`, which gives the colors of its texts.

It holds for every list, menu and question, the file tree, the start screen's menu and the lists in plugins' windows. The boxes of a map and the blocks of a chat are not rows of a list: they keep `map_selected_bg`, `map_selected_fg` and `transcript_selected_bg`.

**Why:** a row in a strong tone is found at a glance, but the colors of icons, folders and Git can't be read on it.

**Limits:**
- A plugin's text on a background of its own keeps both of its colors on the selected row.
- Over the terminal's own background there is no gap, since that color can't be given to a character.

**Rejected:**
- The stripe and gap in every theme: on a faint row the gap hardly shows, and the thin bar was already approved.
- A key for the found letters: the color that reads follows from the row, and a wrong one would be unreadable.
- Each color of the row darkened to its own hue: many dark tones that look alike.
