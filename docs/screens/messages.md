# Messages

How Ruvi says what happened, on the line under the statusline. Questions and the progress window are in [questions.md](questions.md). Pictures: Ruvi 0.3.3, default theme, 100×28 cells, in a terminal window frame.

## What it is for

To report a result or an error without taking the keyboard.

## States

### One line

It stays until the next message or command, and takes no key.

![An error on the bottom line](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/n-error.png)

### Longer than the line

It wraps over the rows above, statusline included, and waits for a key.

![A message of two rows](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/n-hit.png)

### Taller than the screen

It takes the whole screen, one page at a time, with `-- More --`.

![A message in pages](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/n-more.png)

### History

`:messages` opens the last 500 messages in a read-only tab, newest last. Questions aren't kept, and nothing is saved to disk.

![The message history](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/n-messages.png)

### What a program printed

`:!` shows it in a read-only tab too, errors included.

![What a program printed](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/n-program.png)

### Question of `:s`

With the `c` flag, `:s` asks about each match on this line: yes, no, all, stop, or this one and stop.

![Confirming a substitution](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/q-subst.png)

## Actions

| Where | Keys | What they do |
| --- | --- | --- |
| Message of several rows | `<CR>`, `<Esc>`, `<C-c>` | Close |
| | Any other key | Close and run the key |
| Pages | `<Space>`, `b`, `d`, `u` | Page or half a page, down and up |
| | `j`, `k`, `g`, `G` | Line down and up, first and last page |
| | `q`, `<Esc>`, `<C-c>` | Close |
| `:s` with `c` | `y`, `n`, `a`, `q`, `l` | Answer |

These keys are fixed. `:messages clear` empties the history.

## Colors

| On screen | Theme key |
| --- | --- |
| Message | `cmdline_fg`, `cmdline_bg` |
| `Press ENTER` and `-- More --` | `more_msg_fg` |
| The match `:s` asks about | `cursearch_fg`, `cursearch_bg` |

## Idea or terminal

- **Keep:** a message never takes the keyboard while it fits; a long one can be read to its end; the history has them all.
- **Only the terminal:** sharing the line with the commands, and the pages.

## Not built yet

- These don't have the shared look of [0099](../decisions/0099-one-look-for-every-box.md).
- An error has the same color as any other message.
- `:ls` joins its entries with `|` instead of giving each its own row.
- The history's tab is called `[No Name]`.
