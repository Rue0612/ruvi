# Key hints

The panel that lists the keys that can come next. It follows Rue's which-key setup in Neovim. Pictures: the `catppuccin-mocha` theme, no Nerd Font.

## What it is for

To see what you can type after a key that starts a longer command, without leaving the file.

## States

### 1. Low band (default)

Across the whole bottom, over the status line, with four rows of keys. Above them: the keys typed so far, what they wait for (`Delete inside`), how many keys there are, and `Bksp back`, `Esc close`.

![Low band](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/band.png)

Groups come last, as `+Name`:

![Leader keys](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/leader.png)

### 2. Corner box

At the bottom right, above the status line, in one or two columns, with up to 12 rows of keys.

![Corner box](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/corner.png)

![Corner box on a small screen](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/small-corner.png)

### 3. The list doesn't fit

The title row says how much is shown and which key shows more. On the last screenful it names the key back.

![First screenful](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/small.png)

![Last screenful](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/scrolled.png)

### 4. Cursor near the bottom

The panel never covers the cursor's row: it moves to the top or gets shorter.

![Cursor in the middle of a short screen](https://raw.githubusercontent.com/Rue0612/ruvi-media/1f01fefbf5cc09237946a251ef12f9b15ecddf5d/ruvi/key-hints/low-cursor.png)

## Actions

| Action | Key |
| --- | --- |
| Run one of the listed keys | that key |
| Go back one key | `<BS>` |
| Next / previous screenful | `<C-d>` / `<C-u>`, mouse wheel over the panel |
| Close | `<Esc>` |

Settings: `which_key`, `which_key_position` (`bottom` or `corner`), `which_key_rows` (`0` is 4 at the bottom, 12 in the corner).

## Colors

The box, the typed keys, the title and the key names are those of every dialog. `which_key_desc_fg` for descriptions, `which_key_group_fg` for groups, `which_key_separator_fg` for register and mark contents.

## Idea or terminal

Any front end keeps: the two places, the number of rows, the count of what is hidden, never covering the cursor's line. The terminal forces whole cells and columns that flow downwards.

## Choices

- Low band by default, corner box as an option, rows configurable (Rue, 2026-12-29).
- The panel takes at most half of the screen's height.
- A column is as wide as its own widest entry, at least 14 cells. Neovim uses one width, at least 20, which would hide keys that the picked drawing shows.
- Scrolling moves a whole screenful, so `13–24 of 24` is exact.

