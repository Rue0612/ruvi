# Main window

The code, with the tabs above it, the gutter at its left and the statusline below. Pictures: Ruvi 0.3.3, the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame, with a scripted stand-in language server.

## What it is for

To read and change files.

## States

### Normal mode

With three tabs, one of them the preview tab, a mark, Git changes, folds and two problems. A file Git doesn't track has no signs, as all its lines are new.

![Normal mode](https://raw.githubusercontent.com/Rue0612/ruvi-media/43fbe175de9518124726c355dfba6159d943cca1/ruvi/statusline-mode-apart/normal.png)

### Visual mode

![Lines selected](https://raw.githubusercontent.com/Rue0612/ruvi-media/43fbe175de9518124726c355dfba6159d943cca1/ruvi/statusline-mode-apart/visual.png)

### Insert mode

The `●` in the tab and in the statusline says that the file has unsaved changes.

![Insert mode](https://raw.githubusercontent.com/Rue0612/ruvi-media/43fbe175de9518124726c355dfba6159d943cca1/ruvi/statusline-mode-apart/insert.png)

### Uses of a word

The cursor rests on the field `attempts`. The variable of the same name stays dark: it is another thing.

![The uses of a field lit in the text](https://raw.githubusercontent.com/Rue0612/ruvi-media/613529d465485cda9d02c61b9c1a4469de0df895/ruvi/gutter/uses.png)

### Two windows

Only a comparison and a review show two files side by side ([diff.md](diff.md), [review.md](review.md)). Everything else opens in a tab, or in a panel under the code ([diagnostics.md](diagnostics.md)).

## Parts

| Part | What it shows | Options |
| --- | --- | --- |
| Tabs | One per open file, with the folders that tell equal names apart. The current one stands apart behind a stripe and a gap, the preview tab has a dotted `┋` and an italic name. After the name: the number of errors, or else `●` for unsaved changes. `‹3` and `5›` count the tabs that don't fit | `showtabline`, `max_file_tabs`, `tab_close_button`, `tab_preview_animation` |
| Gutter | Marks and problems, line numbers, folds, Git changes, each in its own column | `signcolumn`, `foldcolumn`, `statuscolumn.marks`, `git_signs.enabled` |
| Text | Syntax colors, indent guides, cursor line, and the messages of problems | `cursorline`, `scrolloff` |
| Uses of a word | A background behind each use of what the cursor rests on; a selection or a search match covers it | `highlight_word`, `updatetime` |
| Names | The color of what the language server says each one is, in closed folds too (decision 0159) | `server_colors` |
| Inside lines | Types and parameter names, off by default | `inlay_hints` |
| Statusline | Mode, set apart by a stripe and a gap; Git branch; file, `●` for unsaved changes, number of errors and warnings as blocks, changed lines; file type and `line:column` | `statusline.style` |

A part of a file in another language has that language's colors, as in Markdown (decision 0148):

![Markdown with links, bold text and code blocks in color](https://raw.githubusercontent.com/Rue0612/ruvi-media/5a2dffef24ad96c97452fa977c36006d967ff8c2/ruvi/language-inside-another/after.png)

Names have the color of what they are, also in a closed fold: here `check` and `limit` are parameters and `io` is a module.

![Two closed folds, with the names in their lines in color](https://raw.githubusercontent.com/Rue0612/ruvi-media/e4a9d5771a3ed8d27a9a8296127a38a1617e3b6c/ruvi/server-colors-2/catppuccin-mocha-folds-after.png)

Inlay hints are italic, so they differ from the code without depending on color:

![Inlay hints](https://raw.githubusercontent.com/Rue0612/ruvi-media/ca62c63929a1da6e3cef564f469e08ec0803e1c7/ruvi/stitch-20261230/545-depois.png)

## Actions

| Action | Default key |
| --- | --- |
| `tab.next`, `tab.prev` | `gt`, `gT` |
| `tab.pin` | `<leader>k`: keep this tab, as a double click on it does. It is no preview then, and stays when old files close (`max_file_tabs`) |
| `window.switch_recent` | `<S-Tab>`: the last window used |
| `fold.toggle` | `za` |

A click opens a tab or a fold. Editing keys are in `:help keys` and `:help motions`.

## Colors

| On screen | Theme key |
| --- | --- |
| Line numbers | `gutter_fg`, `gutter_active_fg` |
| Cursor, its line, selection | `cursor_bg` (the terminal's own color without it), `cursorline_bg`, `visual_bg` |
| Uses of a word | `word_bg` |
| Marks, folds | `mark_sign_fg`, `foldcolumn_fg`, `folded_fg`, `folded_bg` |
| Git changes | `git_add_fg`, `git_change_fg`, `git_delete_fg` |
| Problems | [diagnostics.md](diagnostics.md#colors) |
| Indent guides, the scope of the cursor | `indent_guide_fg`, `indent_scope_fg` |
| Mode | `statusline_mode_fg` on `statusline_mode_bg`, `statusline_insert_bg`, `statusline_visual_bg`, `statusline_replace_bg`, `statusline_command_bg`, `statusline_other_bg` |
| Counts in the statusline | `diagnostic_error_block_bg`, `diagnostic_warn_block_bg`, `git_add_fg`, `git_change_fg`, `git_delete_fg` |
| Rest of the statusline | `statusline_fg`, `statusline_bg`, `statusline_devinfo_fg`, `statusline_devinfo_bg` |
| Tabs | The `tabline_*` keys |

## Idea or terminal

- **Keep:** the mode always in sight, by name and color; one tab per open file, and a preview tab; unsaved changes, problems and Git changes told by a sign besides the color.
- **Only the terminal:** `~` on the rows after the end of the file, one column per kind of sign, and no split of the screen.

## Choices

- Every open file is a tab, with one preview tab: [0048](../decisions/0048-every-file-is-a-tab.md)
- The current tab stands apart, and a tab has one mark: [0127](../decisions/0127-one-mark-per-tab.md)
- The terminal never splits the screen: [0051](../decisions/0051-no-splits-in-the-terminal.md)
