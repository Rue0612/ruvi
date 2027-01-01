# Search

One palette for every search: type to filter, move, and choose. Pictures: the `catppuccin-mocha` theme, 100×28 cells, with a Nerd Font, in a terminal window frame.

## What it is for

To get to a file, a line, a help topic, a key, a command, a theme or a tab by typing part of it.

| Key | List | `<CR>` |
| --- | --- | --- |
| `<leader>sf` | Files of the project | Opens |
| `<leader>sg`, `<leader>sw` | Text in the project, or the word under the cursor | Opens at the line |
| `<leader>sd` | Problems of the open files, each with the mark of its severity | Goes to the place |
| `<leader>s/` | Text in the open files, also what isn't saved | Goes to the match |
| `<leader>/` | Lines of the open file, from the cursor's | Goes to the match |
| `gO` | Symbols of the open file, indented by what holds them, each with its kind | Goes to the name |
| `gW` | Symbols of the project, each with its kind, what holds it, its file and line | Goes to the name |
| `<leader>sh` | Help topics | Opens the help |
| `<leader>sk` | Keys | Runs the key, or says which to press |
| `<leader>sc` | Commands | Puts the command on the command line |
| `<leader>ss` | All the searches, each with its key | Opens the search |
| `<leader>sr` | The last search, with its text and row | As in that list |
| `<leader>sn` | Ruvi's config files | Opens |
| `<leader>gf` | Files changed since the last commit, each with its letter at the right: `M`, `A`, `?` or `D` | Opens |
| `<leader>st` | Themes, the built-in ones first. The screen shows the selected one | Keeps it, and writes it in `config.toml` ([decision 0153](../decisions/0153-choosing-a-theme-saves-it.md)) |
| `<leader>s.` | Recent files, only with that history on | Opens |
| `<leader><leader>` | Open tabs | Goes to the tab |
| `<leader>hp` | What waits for you in the plugins' chats | Goes to it |

## What is on the screen

Near the top and centered, three fifths of the screen wide (64 to 100 columns), and only as tall as its results. From the top:

1. **The search field,** with the list's name and count at its right: `12`, or `3 of 12` when the text leaves some out.
2. **The list.** When it doesn't fit, a row says which part is shown (`1–8 of 12`).
3. **The keys,** and what each does.

The code behind is dimmed, except behind the themes, whose colors it shows. On a small screen the empty rows go first, then the keys.

`picker_layout` in `config.toml` adds the text of the selected file ([decision 0103](../decisions/0103-a-search-can-show-the-selected-file.md)):

| Value | Where the text is | Needs |
| --- | --- | --- |
| `"palette"` (default) | Nowhere, and no file is read | |
| `"side"` | At the right of the list | 90×16 cells, or else it is stacked |
| `"stacked"` | Under the list | 50×20 cells, or else it is the palette |

With a text, the window takes most of the screen, and the list's name is the window's title. Keys, commands, themes and what waits in chats have no text: they are always a palette.

## States

Files:

![The file search](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/files.png)

Text:

![Searching text](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/grep.png)

Text in the open files, also a line that isn't saved:

![Searching text in the open files](https://raw.githubusercontent.com/Rue0612/ruvi-media/5889e721de070903832d11a32f840ef1a1b0f55d/ruvi/open-grep/open-files.png)

Help:

![The help search](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/help.png)

Commands:

![The commands search](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/commands.png)

Lines of the open file:

![The lines of the open file](https://raw.githubusercontent.com/Rue0612/ruvi-media/7e40bda6b85c26657b7a34a466458cec68d2ef4f/ruvi/search-keys/lines.png)

Symbols of the open file, indented by what holds them:

![The symbols of the open file](https://raw.githubusercontent.com/Rue0612/ruvi-media/f2dbc4fa1451f7007982de366ffe7505a6c3a7e3/ruvi/search-symbols/file.png)

While searching, what holds each one is named beside its kind:

![Searching the symbols of the open file](https://raw.githubusercontent.com/Rue0612/ruvi-media/f2dbc4fa1451f7007982de366ffe7505a6c3a7e3/ruvi/search-symbols/file-search.png)

Symbols of the project:

![The symbols of the project](https://raw.githubusercontent.com/Rue0612/ruvi-media/f2dbc4fa1451f7007982de366ffe7505a6c3a7e3/ruvi/search-symbols/project.png)

Problems of the open files:

![The problems of the open files](https://raw.githubusercontent.com/Rue0612/ruvi-media/7e40bda6b85c26657b7a34a466458cec68d2ef4f/ruvi/search-keys/problems.png)

All the searches, with the key that opens each:

![The list of searches](https://raw.githubusercontent.com/Rue0612/ruvi-media/f2dbc4fa1451f7007982de366ffe7505a6c3a7e3/ruvi/search-symbols/searches.png)

Files changed since the last commit:

![The changed files](https://raw.githubusercontent.com/Rue0612/ruvi-media/89eebe82580174831d270d67b43af76c4e04a75a/ruvi/changed-files/list.png)

Themes, where moving changes the whole screen:

![The list of themes, with `ruvi-light` selected](https://raw.githubusercontent.com/Rue0612/ruvi-media/3a81db8c17291605ec626c357c28ba97d4a8d089/ruvi/theme-picker/light.png)

After `<CR>`, the message line says that the theme is saved:

![The chosen theme, saved in `config.toml`](https://raw.githubusercontent.com/Rue0612/ruvi-media/817d5f5b0f2c1219f06555f5c517523c9124503e/ruvi/save-theme/saved.png)

When `config.toml` can't be written, it says why, and the theme stays until Ruvi closes:

![A theme that couldn't be saved](https://raw.githubusercontent.com/Rue0612/ruvi-media/817d5f5b0f2c1219f06555f5c517523c9124503e/ruvi/save-theme/failed.png)

A theme that can't load says so, and the screen keeps the one in use:

![A theme that can't load](https://raw.githubusercontent.com/Rue0612/ruvi-media/3a81db8c17291605ec626c357c28ba97d4a8d089/ruvi/theme-picker/broken.png)

A list longer than the room:

![A longer list](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/long.png)

Open tabs, which opens ready to choose, so keys act on the selected row until `/`:

![The open tabs](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/tabs.png)

Nothing found:

![No matches](https://raw.githubusercontent.com/Rue0612/ruvi-media/16a9136825be923c4b7ab92b19684e792dca221f/ruvi/search-palette-2/nomatch.png)

With the text at the side:

![The selected file's text beside the list](https://raw.githubusercontent.com/Rue0612/ruvi-media/4fed1d34caf29db22f639e38cffdf19a86a5b771/ruvi/search-preview/side.png)

With the text under the list:

![The selected file's text under the list](https://raw.githubusercontent.com/Rue0612/ruvi-media/4fed1d34caf29db22f639e38cffdf19a86a5b771/ruvi/search-preview/stacked.png)

A text search shows the line it found, marked:

![A text search with the line it found](https://raw.githubusercontent.com/Rue0612/ruvi-media/4fed1d34caf29db22f639e38cffdf19a86a5b771/ruvi/search-preview/side-text.png)

Help shows the topic:

![The help search with the topic's text](https://raw.githubusercontent.com/Rue0612/ruvi-media/4fed1d34caf29db22f639e38cffdf19a86a5b771/ruvi/search-preview/side-help.png)

An open file shows the editor's text, also when it isn't saved:

![An open file with a line that isn't saved](https://raw.githubusercontent.com/Rue0612/ruvi-media/4fed1d34caf29db22f639e38cffdf19a86a5b771/ruvi/search-preview/unsaved.png)

When a file isn't shown, the area says why, such as `Larger than 1 MiB`, `Not a text file` or that it takes too long:

![A file that is too large to show](https://raw.githubusercontent.com/Rue0612/ruvi-media/4fed1d34caf29db22f639e38cffdf19a86a5b771/ruvi/search-preview/large.png)

While a file is read, the last text stays for a moment, so moving fast doesn't flicker. The list never waits for it.

While the files are being listed or searched, the count says `scanning...` or `searching...`.

## Actions

| Keys | What they do |
| --- | --- |
| `<C-n>` / `<C-p>`, `<C-j>` / `<C-k>`, arrows | Move |
| `<CR>` | Choose |
| `<C-t>` | Show the file in the file tree, or a waiting item on its map |
| `<C-u>` / `<C-w>` | Clear the text / delete a word |
| `<Esc>` / `<C-c>` | Close |
| Mouse wheel | Over the text, moves the text; over the list, moves the selection |

The keys of the open tabs are under `[keymaps.tab_list]`: `<CR>`, `d`, `x`, `/`, `m`, `j`, `k`, `q`, `<Esc>`. `m` or a right click on a tab opens a [menu](context-menu.md) with them.

The lists open with the actions `picker.files`, `picker.grep`, `picker.word`, `picker.lines`, `picker.symbols`, `picker.project_symbols`, `picker.problems`, `picker.changes`, `picker.help`, `picker.keymaps`, `picker.commands`, `picker.config`, `picker.themes`, `picker.searches`, `picker.resume`, `picker.recent` and `picker.buffers`.

## Colors

| On screen | Theme key |
| --- | --- |
| Box | `dialog_bg`, or `float_bg` mixed with `fg` |
| Box's bar | `gutter_fg` |
| Search field | `float_bg` |
| Selected row and its bar | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)), `float_border_fg` |
| Text | `float_fg` |
| Matched letters | `dialog_match_fg`, or `statusline_mode_bg` |
| Count, folders, what keys do | `plugin_muted_fg` (`sign_fg` when not set) |
| Keys | `dialog_key_fg` |
| Letter of a changed file | `git_add_fg`, `git_change_fg`, `git_delete_fg` |
| File icons | `[file_icons]` of the theme |
| Behind the file's text | `float_bg` |
| Line that was found | `cursorline_bg` |
| Line numbers | `gutter_fg` |
| The file's text | The syntax colors |

## Idea or terminal

**Keep in any front end:**

- One search window for every list.
- A field with the list's name and count, the list, the keys, and why a list is empty.
- The palette is only as tall as its results.
- The list never waits for a file's text, and selecting a file starts nothing.

**Only because of the terminal:**

- The sizes in cells, and the smallest screen for each layout.

## Choices

- The box is the one of every card, list and menu (`ruvi-tui/src/ui/block.rs`), with no border, no marker on the selected row, and the code behind dimmed.
- The list of themes doesn't dim the screen: its colors are what you choose. A preview never replaces the theme in use, so every way out of the list gives it back.
- Rejected: a large float, and a small one at the bottom for the open tabs.

## Not built yet

- The keys list shows keys that only work in a chat or a map, although `:help` says those are left out. Seen on screen, not looked into.
