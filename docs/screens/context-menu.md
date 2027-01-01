# Right-click menu

The actions of what is under the pointer or the cursor. Pictures: Ruvi 0.6.0, 100×28 cells unless they say otherwise, in a terminal window frame. `:help right-click` says what each place offers.

## What it is for

To find an action without knowing its key, and to learn the key: each action has its own beside it. There is one menu for every place.

## States

### On the text of a window

Under the line it was asked for on. A line with a name parts the groups.

![On the text](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/code.png)

Without room under the line, it goes over it, so the line stays in sight:

![Over the line](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/above.png)

With text selected, it offers what can be done with the selection:

![On a selection](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/selection.png)

### On an entry of the file tree and on a tab

![On an entry of the file tree](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/tree.png)

![On one of the open tabs](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/tabs.png)

### In a chat and on a map

It is of the selected message or card, then of the chat or the map itself.

![On a message](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/chat.png)

![On a card](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/map.png)

### On a small screen

The empty rows between groups go first. What still doesn't fit scrolls with the selection, and `▲` and `▼` say that there is more. Long labels are cut with `…`. Here the screen has 30×7 cells:

![On a small screen](https://raw.githubusercontent.com/Rue0612/ruvi-media/195c41355eb5c85dbf57f32ccbac13fcc4c7dd10/ruvi/keyboard-menu/tiny.png)

It can't open on fewer than 6 columns. Where there is nothing to offer, such as the home screen, the message line says `No menu here`.

## Actions

| `config.toml` name | Key | What it does |
| --- | --- | --- |
| `context_menu.open` | `<leader>m`, in Normal and Visual mode | Open it at the cursor, or at the selected message or card |
| `file_tree.menu` | `m` | Open it on the selected entry |
| `tab_list.menu` | `m` | Open it on the selected tab |

A right click opens it at the pointer: the cursor or the selection goes there first, unless text is selected. In the menu, the key beside an action runs it, and so does a click. The keys are the user's from `[keymaps]`; on text, an action whose key the user took away stays, without one. `j` and `k` move, `<CR>` runs the selected one, and `<Esc>` or a click beside the menu closes it.

## Colors

| What | Theme key |
| --- | --- |
| Box and its bar | the shared box ([decision 0099](../decisions/0099-one-look-for-every-box.md)), `gutter_fg` |
| Keys | `dialog_key_fg` |
| Actions | `float_fg` |
| Selected row | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)) |
| Name of a group, and its line | `plugin_muted_fg`, `gutter_fg` |
| `▲` and `▼` | `float_border_fg` |

## Idea or terminal

**Keep:** one menu for every place, each key beside its action, the same menu with and without the mouse, and the line it was asked for on in sight.

**Only the terminal:** the line made of characters, and dropping empty rows before scrolling.

## Choices

- A small block at the pointer: Rue picked it over a panel at the bottom and a searchable list in the middle.
- No title and no row of keys, and the screen behind isn't dimmed: it is small and short-lived.
- In the file tree and the open tabs the key is `m` alone, since keys there act on the row.

## Not built yet

- A key for the menu of a tab in the tabline, of a line's number and of the debugger's panel. `<leader><leader>` then `m` has the tab's actions, `<leader>db` sets a breakpoint, and `w` watches a variable.
