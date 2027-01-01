# Messages, `:s` and rename

What Ruvi says on its last rows, what `:s` shows while it is typed and while it asks, and the box for a new name. `:help keys`, `:help search` and `:help config` say what the keys do. Pictures: Ruvi 0.4.0 with this change, the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame.

## What it is for

To report without taking the keyboard, and to show what a change over many lines will do before it is made.

## States

### Error on one line

Errors have `▲` and the error color. Other messages have the color of the command line. Neither takes a key.

![An error](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/err.png)

### A language that isn't installed

Why the file has no colors, and the command that installs its language. Once for each language, gone with another file ([decision 0147](../decisions/0147-a-missing-language-is-said-with-its-command.md)).

![A file without colors](https://raw.githubusercontent.com/Rue0612/ruvi-media/20a40c270f650459481c3ac82a611064267d8c37/ruvi/missing-language/editor.png)

### Longer than the line

A box over the bottom rows, as wide as the screen, with the keys that close it. It goes over a chat, a map or a start screen too. A list such as `:ls` has one entry per row, and an error has the bar in the error color. One taller than the screen has pages: the box takes the screen, and says which lines are shown.

![A list](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/ls.png)

![A long error](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/longerr.png)

### `:s` while the pattern is typed

The file and the preview show every match in the search colors. The preview is a strip over the statusline: its title and the totals in a line, the first two lines with a match, an empty row, and the letters the command takes. The statusline has the pattern in place of the file's name. With only `:s/` typed there are no lines and no totals, and without a match the totals are 0.

![Finding](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/find.png)

### `:s` while the new text is typed

The preview shows the lines as they would be, with the new text filled, and the statusline says `word → term`. A letter that is on has `✓` and is bold. When both texts are too long for the statusline, the start they share is left out.

![Replacing](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/replace.png)

A long line starts shortly before its first change. A narrow window shows the letters without their words. A low one drops the empty row first, then lines.

### `:s` with `c`

The question takes the place of the statusline and the command line, so it covers no text. The match it asks about has the current match's colors, and the right end says which one of how many it is.

![Asking about a replacement](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/ask.png)

### Rename

`grn` opens a box under the name, with the name in it. The screen behind isn't dimmed. If the text at the name changed meanwhile, nothing is renamed.

![Renaming](https://raw.githubusercontent.com/Rue0612/ruvi-media/72bba9a9408ee0194630105413626c7cf205c566/ruvi/messages-and-substitute/rename.png)

## Actions

| Where | Keys | What they do |
| --- | --- | --- |
| Long message | `<CR>`, `<Esc>`, `<C-c>` | Close |
| | Any other key | Close and run the key |
| Pages | `:help keys` | Move, close |
| `:s` with `c` | `y`, `n`, `a`, `l`, `q` | Replace, skip, replace all, replace and stop, stop |
| Rename | `lsp.rename` (`grn`), `<CR>`, `<Esc>` | Open, rename, cancel; a click moves the cursor |

Options: `:set inccommand=nosplit` turns the preview off, and `which_key = false` its letters.

## Colors

| What | Theme key |
| --- | --- |
| Boxes | [questions.md](questions.md#colors) |
| Error | `plugin_error_fg` |
| Preview | `float_bg`, `float_fg`; quiet text is mixed from the two |
| Line of its title | `gutter_fg` |
| Text that is found | `search_fg`, `search_bg` |
| New text | `float_bg` on `git_add_fg` |
| Letters that are on | `dialog_key_fg` |
| Match that is asked about | `cursearch_fg`, `cursearch_bg` |

## Idea or terminal

- **Keep:** what will change is seen before `<CR>`, with the number of matches; errors differ from other messages by more than a color; a long message can be read to its end.
- **Only the terminal:** messages, commands and questions share the last rows, and pages.

## Choices

- One look, and why the preview has no bar: [0099](../decisions/0099-one-look-for-every-box.md)
- Rules for reading: [Easy to read](README.md#easy-to-read)

## Not built yet

`:s` has no field of its own: it is typed on the command line, like any command.
