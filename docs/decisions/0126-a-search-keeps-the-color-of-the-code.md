# 0126. A search can keep the color of the code, and a theme can color the cursor

Accepted, 2026-12-30. Rue picked the look from pictures of the real screen: matches on a bright block, with letters in the color of their code, darker and bold. The names of the keys, and what is current between two matches, are the coordinator's and can still change.

**Decision:**
- **`search_fg = "syntax"` and `cursearch_fg = "syntax"`** keep the hue of each letter. It gets darker or lighter, whichever reads better on the block, only until its contrast is 7:1, and it is bold. The search in a chat and the preview of `:s` follow the same rule.
- **Text in the normal text color has no hue to keep.** It becomes the theme's color that reads best on the block, as on the block of a diagnostic (0123).
- **The match under the cursor is the current one,** in every theme. Between matches there is none. While `:s` is typed no match is current, and `:s///c` marks the one it asks about.
- **`cursor_bg` is the color of the terminal's cursor.** Without it, or with `"none"`, Ruvi sends nothing. With it, Ruvi asks for the color (OSC 12) and gives back the terminal's own (OSC 112) on exit, on suspend and after a panic. Nothing can give it back after `kill -9`.
- **The cell under a block cursor changes when it wouldn't read.** Terminals such as Alacritty draw the letter there in the background color of its cell. When that is less than 4.5:1 on `cursor_bg`, as on a bright match, the cell gets a color of the theme that reads.

**Why:** several hues on one bright block are harder to read than one, so they need more than the usual 4.5:1. Oklab keeps a hue while its lightness changes.

**Rejected:**
- One dark color for all letters, letters in exactly the color of their code, and 4.5:1: Rue saw each and chose this one.
- Leaving out `search_fg` to mean this: a key left out keeps the color of the parent theme, so themes that set only `search_bg` would change.
- Keys for the contrast and for bold: no theme needs another value yet.
- The last match that `n` reached as the current one: the cursor had left it, and the statusline counts from the cursor.
