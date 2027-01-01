# Messages

The list of earlier messages, and what a program printed. The message itself, an error, a long one and the question of `:s` are in [messages-and-substitute.md](messages-and-substitute.md). Questions and the progress window are in [questions.md](questions.md). Pictures: Ruvi 0.3.3, the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame.

## What it is for

To read again what Ruvi said, and to read what a program said.

## States

### History

`:messages` opens the last 500 messages in a read-only tab, newest last. Questions aren't kept, and nothing is saved to disk.

![The message history](https://raw.githubusercontent.com/Rue0612/ruvi-media/0960e2d2e5bf287e26f5ccfecd8d82e1989e3c91/ruvi/message-fixes/m-messages.png)

### A plugin's site that Ruvi blocked

The message line says which site a plugin tried to reach, once for each, and never how to allow it ([decision 0150](../decisions/0150-ruvi-says-which-site-it-blocked.md)).

![A blocked site](https://raw.githubusercontent.com/Rue0612/ruvi-media/7cbbd221090f412e38e91a9411a867cb23b104fc/ruvi/blocked-site/1-blocked.png)

### What a program printed

`:!` shows it in a read-only tab too, errors included.

![What a program printed](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/n-program.png)

### What the registers hold

`:reg` shows them in the box of a long message, not in a tab ([decision 0138](../decisions/0138-registers-are-shown-and-not-kept.md)).

![The registers](https://raw.githubusercontent.com/Rue0612/ruvi-media/34fd8729b57d73cf30ac731fd52e38a3a6b97026/ruvi/registers/reg.png)

### Marks and jumps

`:marks` and `:jumps` use the same box, and `:messages` doesn't keep them either.

![The marks](https://raw.githubusercontent.com/Rue0612/ruvi-media/af22c30e65f76b3dc4fb2f9d97c58fb42be3d87e/ruvi/marks-jumps-pages/marks.png)

![The jump list](https://raw.githubusercontent.com/Rue0612/ruvi-media/af22c30e65f76b3dc4fb2f9d97c58fb42be3d87e/ruvi/marks-jumps-pages/jumps.png)

## Actions

Both are read-only tabs with the keys of any file. `:messages clear` empties the history. Colors are the editor's.

## Idea or terminal

**Keep:** the history has every message, also one that left the screen.
