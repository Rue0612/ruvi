# Right-click menu

One menu for every place in Ruvi: a box at the pointer with the actions of what you clicked, each with its key. It needs `mouse = true` (the default). Pictures: Ruvi at `ede6406`, default theme, 100×28 cells, without a Nerd Font, in a terminal window frame.

## What it is for

To do something with the thing under the pointer, and to learn the key that does the same.

## States

### Where it opens

| Right click on | Actions |
| --- | --- |
| Text of a window | Paste; with a selection, Copy, Cut, Paste. In a file with a language, also the `LSP` group: Go to definition, References, Rename, Code actions, Documentation |
| A tab of the tabline | Go to tab; Save and close, Close |
| A row of the open tabs | Go to tab; Save and close, Close |
| A file tree entry | Open; `File`: New file, Rename; `Clipboard`: Copy, Cut, Paste, Copy path; Move to trash |
| A message of a plugin's chat | Open message, Copy message, Mark to reply (or Unmark), then the `Chat` group |
| The text box or an empty part of a chat | The `Chat` group: Write a message, Show on map (when there is a card), Next pending, What waits for you |
| A card or node of a plugin's map | The plugin's actions, under its headings, then the `Map` group: Go up, Show the whole map, Frame the node, Go back, each only where it applies |

What you click is selected first: the cursor moves there (unless text is selected), and so do the chat's message and the map's card. In text, the menu opens in Normal and Visual mode only.

Nothing opens on a plugin's home tab, or on a map while it shows code or a text box.

In a file of code:

![Menu on code, with the LSP group](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/menu-code.png)

With a selection:

![Menu on a selection](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/menu-sel.png)

On a tab:

![Menu on a tab](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/menu-tab.png)

In the file tree:

![Menu in the file tree](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/menu-tree.png)

The open tabs, a chat and a map are not pictured.

### The box

- No border and no title: a filled block with a bar on its left.
- Each row is the key, then the label. `<CR>` is drawn as `⏎`.
- The selected row has a `❯`, its own background and bold text.
- Between groups: a blank row, then a thin line that starts with the group's name, when it has one. In a short window the blank row is left out.
- It opens just below the pointer, and moves to stay on the screen. When it can't fit, it scrolls with the selection and shows `▲` and `▼`. A label that doesn't fit ends in `…`.
- Below 6 columns or 1 row it doesn't open.

## Actions

| Input | What it does |
| --- | --- |
| The key beside an action | Takes it. A key of several letters, such as `grn`, is typed whole |
| Left click on a row | Takes it |
| `j`, `k`, arrows | Move. In the file tree and the open tabs, the keys set for moving there |
| `<CR>` | Take the selected action |
| `<Esc>`, or a click beside the menu | Leave |

On text, taking an action types its keys, as if you had.

## Colors

| On screen | Theme key |
| --- | --- |
| Box and label | `float_bg`, `float_fg` |
| Bar and group lines | `float_border_fg` |
| Group name | `float_title_fg` |
| Keys and `❯` | `dialog_key_fg` |
| Selected row | `dialog_selected_bg` |

## Idea or terminal

**Keep in any front end:**

- The same menu everywhere.
- Every action shows its key, so the menu teaches the keyboard.
- Only actions that apply to what you clicked.
- The click selects the thing before the menu acts on it.

**Only because of the terminal:**

- The box sits on whole cells, and has no hover highlight.
- Groups named on their separator line, to save rows.

## Choices

Chosen by Ruvi's author from drawings: a box at the pointer, over a panel at the bottom or a searchable list in the middle; no border or title; group names in gray at the start of the line, not in its middle. There is no record in `docs/decisions/`.

## Not built yet

- No key opens the menu: it needs a mouse.
- In text, tabs, the open tabs and the file tree, the menu shows Ruvi's default keys even if you changed them in `[keymaps]`. Chats and maps show yours.
