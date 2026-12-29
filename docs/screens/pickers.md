# Search

One palette for every search: type to filter, move, and choose. Pictures: default theme, 100×28 cells, with a Nerd Font, in a terminal window frame.

## What it is for

To get to a file, a line, a help topic, a key, a command or a tab by typing part of it.

| Key | List | `<CR>` |
| --- | --- | --- |
| `<leader>sf` | Files of the project | Opens |
| `<leader>sg`, `<leader>sw` | Text in the project, or the word under the cursor | Opens at the line |
| `<leader>sh` | Help topics | Opens the help |
| `<leader>sk` | Keys | Runs the key, or says which to press |
| `<leader>sc` | Commands | Puts the command on the command line |
| `<leader>sr` | Ruvi's config files | Opens |
| `<leader>s.` | Recent files, only with that history on | Opens |
| `<leader><leader>` | Open tabs | Goes to the tab |
| `<leader>hp` | What waits for you in the plugins' chats | Goes to it |

## What is on the screen

Near the top and centered, three fifths of the screen wide (64 to 100 columns), and only as tall as its results. From the top:

1. **The search field,** with the list's name and count at its right: `12`, or `3 of 12` when the text leaves some out.
2. **The list.** When it doesn't fit, a row says which part is shown (`1–8 of 12`).
3. **The keys,** and what each does.

The code behind is dimmed. On a small screen the empty rows go first, then the keys.

## States

Files:

![The file search](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/files.png)

Text:

![Searching text](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/grep.png)

Help:

![The help search](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/help.png)

Commands:

![The commands search](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/commands.png)

A list longer than the room:

![A longer list](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/long.png)

Open tabs, which opens ready to choose, so keys act on the selected row until `/`:

![The open tabs](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/tabs.png)

Nothing found:

![No matches](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/nomatch.png)

While the files are being listed or searched, the count says `scanning...` or `searching...`.

## Actions

| Keys | What they do |
| --- | --- |
| `<C-n>` / `<C-p>`, `<C-j>` / `<C-k>`, arrows | Move |
| `<CR>` | Choose |
| `<C-t>` | Show the file in the file tree, or a waiting item on its map |
| `<C-u>` / `<C-w>` | Clear the text / delete a word |
| `<Esc>` / `<C-c>` | Close |

The keys of the open tabs are under `[keymaps.tab_list]`: `<CR>`, `d`, `x`, `/`, `j`, `k`, `q`, `<Esc>`. A right click on a tab opens a menu with them.

The lists open with the actions `picker.files`, `picker.grep`, `picker.word`, `picker.help`, `picker.keymaps`, `picker.commands`, `picker.config`, `picker.recent` and `picker.buffers`.

## Colors

| On screen | Theme key |
| --- | --- |
| Box | `float_bg` mixed toward `fg` |
| Box's bar | `gutter_fg` |
| Search field | `float_bg` |
| Selected row and its bar | `dialog_selected_bg`, `float_border_fg` |
| Text | `float_fg` |
| Matched letters | `statusline_mode_bg` |
| Count, folders, what keys do | `plugin_muted_fg` (`sign_fg` when not set) |
| Keys | `dialog_key_fg` |
| File icons | `[file_icons]` of the theme |

## Idea or terminal

**Keep in any front end:**

- One search window for every list.
- A field with the list's name and count, the list, the keys, and why a list is empty.
- The window is only as tall as its results.

**Only because of the terminal:**

- The sizes in cells.

## Choices

- The box is the one of every card, list and menu (`ruvi-tui/src/ui/block.rs`), with no border, no marker on the selected row, and the code behind dimmed.
- Rejected: a large float, and a small one at the bottom for the open tabs.

## Not built yet

- A preview of the selected file, at the side or under the list.
- The keys list shows keys that only work in a chat or a map, although `:help` says those are left out. Seen on screen, not looked into.
