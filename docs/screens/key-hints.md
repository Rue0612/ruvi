# Key hints

A panel that lists the keys that can come next, in the style of [which-key.nvim](https://github.com/folke/which-key.nvim). `which_key = false` turns it off. Pictures: Ruvi at `ede6406`, default theme, 100×28 cells, without a Nerd Font, in a terminal window frame.

## What it is for

To finish a command you only remember the start of, and to learn the keys as you use them. It takes no decision and runs nothing by itself: the keys you type go on to the editor as usual.

## When it opens

| After | What it lists |
| --- | --- |
| `<leader>`, `g`, `z`, `Z`, `[`, `]`, `<C-w>`, and any longer unfinished shortcut | The next keys |
| An operator (`d`, `c`, `y`, `>`, `<`) | Motions and text objects |
| `i` or `a` after an operator or in Visual | Text objects |
| `"` | Registers that hold something, with their text |
| `'` or `` ` `` | Marks that are set, with their line or file |
| `v` (charwise Visual) | Motions, until the next key |

While it lists the keys after a prefix that does nothing alone, the prefix doesn't time out: it waits for you.

Keys after `<leader>`:

![Key hints after the leader key](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/leader.png)

Text objects, after `di`:

![Text objects after di](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/textobj.png)

Registers, after `"`:

![Registers](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/registers.png)

Motions, after `d`. Here the panel moved to the top and covers the cursor, which is the gap at the end of this page:

![Motions after d, with the panel at the top](https://raw.githubusercontent.com/Rue0612/ruvi-media/244a311a5dc9d7a13ad4ad19aac0954594448027/ruvi/screens-hints-menu/motions.png)

## Layout

- Full width, at the bottom, right above the command line.
- It is meant to move to the top only when it would cover the cursor (see Not built yet).
- Entries are `key ➜ description`, in columns, filled top to bottom and then left to right. Keys are aligned on the right so the arrows line up.
- Order: letters and digits (lowercase before uppercase of the same letter), then other characters, then special keys. **Groups come last,** as `key ➜ +Name`. A group without a name says how many shortcuts it holds.
- 4 to 25 rows, and never over the command line. A description that doesn't fit ends in `…`.
- The command line shows what was typed, as `<leader> » u`, and on the right `<esc> close`, `<bs> back` and, when the list scrolls, `<c-d> scroll down`, `<c-u> scroll up`. In a narrow window the help on the right is dropped from its end, so what you typed stays.
- With `have_nerd_font`, special keys are drawn as icons.
- Registers and marks are shown on one line each, with `↵` for a line break.

## Actions

These keys are fixed, not set in `[keymaps]`.

| Key | What it does |
| --- | --- |
| `<BS>` | Go back one key |
| `<C-d>`, `<C-u>` | Scroll half a panel, when the list doesn't fit |
| `<Esc>` | Close, and drop what was typed |

The list itself follows your `[keymaps]`: a shortcut you add shows with its `desc`, and one you turn off is left out. Where you bind a key that Vim already uses, your description wins.

## Colors

| On screen | Theme key |
| --- | --- |
| Panel | `bg` |
| Key | `float_fg` |
| Arrow, `»`, register and mark text, help words | `which_key_separator_fg` |
| Description | `which_key_desc_fg` |
| Group name, help keys | `which_key_group_fg` |
| Command line | `cmdline_fg`, `cmdline_bg` |

## Idea or terminal

**Keep in any front end:**

- It opens by itself, only for commands of more than one key, and never needs to be closed to go on typing.
- It shows your shortcuts, not a fixed list.
- Groups are told apart from actions by a mark, not only by color.
- It never covers the cursor.

**Only because of the terminal:**

- A strip across the whole bottom with columns of cells. A graphical version could float a smaller box.
- Using the command line for what was typed and for the help.

## Choices

The layout and behaviour follow the which-key setup Ruvi's author used in Neovim (classic preset, no delay). There is no record in `docs/decisions/`.

## Not built yet

- **A bug:** to decide whether it would cover the cursor, it reads the cursor's column where it means its line. A tall panel moves to the top when it didn't need to, and can cover the cursor; a short one can stay over it.
- No mouse: a click on an entry does nothing.
