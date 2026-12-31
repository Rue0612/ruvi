# Comparing two files

Two files side by side, with their differences. A review of an agent's work has its own page ([review.md](review.md)). Pictures: Ruvi 0.3.3, the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame.

## What it is for

To see what is different between two files, and change either one.

## States

`:diffsplit <file>` opens the other file at the right. Lines that match stay on the same row, with empty filled rows where one side has nothing. The gutter marks each line, `+` added, `-` deleted or `~` changed, and the changed words of a line are underlined.

![Two files compared](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/l-diff.png)

With `windows.diff = "tab"` the other file opens in a tab instead.

## Actions

| Keys or command | What they do |
| --- | --- |
| `]c`, `[c` (`git.next_change`, `git.prev_change`) | Next and previous difference |
| `<C-w>w`, `<C-w>h`, `<C-w>l` | The other window |
| `:diffthis`, `:diffoff` | Compare this window, and stop |

Options: `windows.diff`, `splitright`.

## Colors

| On screen | Theme key |
| --- | --- |
| Added, deleted and changed lines | `diff_add_bg`, `diff_delete_bg`, `diff_change_bg` |
| Changed words | `diff_text_bg` |
| Empty rows that keep the sides aligned | `diff_filler_bg` |
| Line between the windows | `divider_fg` |
| Statusline of the other window | `statusline_inactive_fg`, `statusline_inactive_bg` |

## Idea or terminal

- **Keep:** both sides aligned and scrolling together, and each difference told by a sign besides the color.
- **Only the terminal:** the filler rows, and lines wrapped to half the screen.

## Choices

- The one case, with reviews, where the terminal splits the screen: [0051](../decisions/0051-no-splits-in-the-terminal.md)
- A comparison has a time limit: [0077](../decisions/0077-comparisons-have-a-time-limit.md)
