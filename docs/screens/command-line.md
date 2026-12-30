# Command line and search

The bottom line, where `:`, `/` and `?` are typed, and what Ruvi shows while you type. `:help ex` and `:help search` say what can be typed. Pictures: Ruvi 0.3.3, default theme, 100×28 cells, in a terminal window frame.

## What it is for

To run commands and search, seeing what will happen before `<CR>`.

## States

### Completing a command

The shared box above the line, with each command and what it does.

![Completing a command](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-complete.png)

It also completes arguments, such as files, help topics and options.

![Completing a help topic](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-help.png)

### Searching

Every match is highlighted, and the statusline says which one the cursor is on and how many there are.

![Searching](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-search.png)

### Substitute preview

While `:s` is typed, the text it would replace is highlighted in the file, and a panel at the bottom shows the lines as they would be. In a large file the counts end in `+`: at least that many.

![Preview of a substitution](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-subst.png)

### Rename

`grn` types `:lsprename` and the name under the cursor, for you to change. `<CR>` renames it in the whole project.

![Renaming a function](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/l-rename.png)

## Actions

| Action | Default key |
| --- | --- |
| `cmdline.complete_next`, `cmdline.complete_prev` | `<Tab>`, `<S-Tab>` |
| `cmdline.complete_next_or_history`, `cmdline.complete_prev_or_history` | `<C-n>`, `<C-p>`: the same, or the history when no list is open |
| `cmdline.complete_dismiss` | `<C-e>`: close the list until the next edit |
| `lsp.rename` | `grn` |

`<CR>` runs the line and `<Esc>` leaves it. Options: the `cmdline_completion.*` keys and `inccommand`.

## Colors

| On screen | Theme key |
| --- | --- |
| Line | `cmdline_fg`, `cmdline_bg` |
| List | `float_bg` mixed with `fg`, with a bar in `gutter_fg` |
| Selected row and its bar | `dialog_selected_bg`, `float_border_fg` |
| Name, description | `float_fg`, `plugin_muted_fg` |
| Matches in the text, the current one | `search_fg`, `search_bg`, `cursearch_fg`, `cursearch_bg` |
| Preview panel | `float_bg`, `float_fg`, `float_title_fg`, `float_border_fg`, `gutter_fg`, `divider_fg` |
| New text in the preview | `cursearch_fg`, `cursearch_bg` |

## Idea or terminal

- **Keep:** the preview before confirming, the number of matches, and a list that says what each command does.
- **Only the terminal:** typing on the bottom line. A graphical front end could use a palette.

## Choices

- One look: [0099](../decisions/0099-one-look-for-every-box.md)

## Not built yet

The substitute preview doesn't have the shared look: it has no bar, and its title is in a line.
