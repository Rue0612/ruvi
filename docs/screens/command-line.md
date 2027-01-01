# Command line and search

The bottom line, where `:`, `/` and `?` are typed, and what Ruvi shows while you type. What `:s` shows, and renaming, are in [messages-and-substitute.md](messages-and-substitute.md). `:help ex` and `:help search` say what can be typed. Pictures: Ruvi 0.3.3, the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame.

## What it is for

To run commands and search, seeing what will happen before `<CR>`.

## States

### Completing a command

The shared box above the line, with each command and what it does.

![Completing a command](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-complete.png)

It also completes arguments, such as files, help topics and options.

![Completing a help topic](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-help.png)

### Searching

Every match is highlighted, and the statusline says which one the cursor is on and how many there are. The match under the cursor is the current one, and has its own colors. Between matches there is none.

![Searching](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/c-search.png)

### Typing a program for some lines

`!` with a motion, or on a selection, opens the line with those lines already written. What is typed after the `!` is the program.

![Typing a program for a paragraph](https://raw.githubusercontent.com/Rue0612/ruvi-media/c6cbb107d1d01144eb607b342ab0839b796639b7/ruvi/programs-by-key/1-operator.png)

While a `:!` line runs, the message line says so, and `<C-c>` stops it.

![A program running](https://raw.githubusercontent.com/Rue0612/ruvi-media/ca62c63929a1da6e3cef564f469e08ec0803e1c7/ruvi/stitch-20261230/549-depois.png)

## Actions

| Action | Default key |
| --- | --- |
| `cmdline.complete_next`, `cmdline.complete_prev` | `<Tab>`, `<S-Tab>` |
| `cmdline.complete_next_or_history`, `cmdline.complete_prev_or_history` | `<C-n>`, `<C-p>`: the same, or the history when no list is open |
| `cmdline.complete_dismiss` | `<C-e>`: close the list until the next edit |

`<CR>` runs the line and `<Esc>` leaves it. Options: the `cmdline_completion.*` keys and `inccommand`.

## Colors

| On screen | Theme key |
| --- | --- |
| Line | `cmdline_fg`, `cmdline_bg` |
| List | `dialog_bg`, or `float_bg` mixed with `fg`, with a bar in `gutter_fg` |
| Selected row and its bar | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)), `float_border_fg` |
| Name, description | `float_fg`, `plugin_muted_fg` |
| Matches in the text, the current one | `search_fg`, `search_bg`, `cursearch_fg`, `cursearch_bg`. The text can keep the hue of the code |

## Idea or terminal

- **Keep:** the number of matches, and a list that says what each command does.
- **Only the terminal:** typing on the bottom line. A graphical front end could use a palette.

## Choices

- One look: [0099](../decisions/0099-one-look-for-every-box.md)
