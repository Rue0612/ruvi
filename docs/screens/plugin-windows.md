# Windows of plugins

What a plugin opens with `ui/open`: a list, a text, a form. The plugin sends lines and names styles; Ruvi draws the box. The questions of a plugin are in [questions.md](questions.md). Pictures: Ruvi 0.3.3 with this change, the `catppuccin-mocha` theme, 100×28 cells, without a Nerd Font, in a terminal window frame. The windows of the harness are real; the others come from a stand-in plugin.

## What it is for

To let a plugin show things and take a choice, looking like the rest of Ruvi, with Ruvi saying which plugin it is.

## States

### Floating window

The shared box ([0099](../decisions/0099-one-look-for-every-box.md)): the title, `Plugin <name>` at the right end of its row, the lines, the keys. The screen behind is dimmed. The window is as tall as its lines need, up to the height the plugin or `config.toml` gives, and grows downward when lines are added. A list has a selected row. Headings and notes can't be selected.

![Models in the harness](https://raw.githubusercontent.com/Rue0612/ruvi-media/d0fd104c66483b26166e5c1a15d59b29010aad4b/ruvi/one-look/plugin-windows/models.png)

![Spending limits in the harness](https://raw.githubusercontent.com/Rue0612/ruvi-media/d0fd104c66483b26166e5c1a15d59b29010aad4b/ruvi/one-look/plugin-windows/limits.png)

### Longer than the window

It scrolls, and the last row of keys says which choices show. A long text counts rows instead. When the plugin puts another page in the same window, with a title of its own, that page starts at its top. A page that only changes stays where you scrolled it.

![A long list](https://raw.githubusercontent.com/Rue0612/ruvi-media/d0fd104c66483b26166e5c1a15d59b29010aad4b/ruvi/one-look/plugin-windows/list.png)

### With more about the chosen line

A list may have a text for each line. The one of the selected row shows under the list, below a rule, and changes with the cursor. The room for it stays the same, so nothing moves. A text that is too long ends in `…`.

![The notes of a project in the harness](https://raw.githubusercontent.com/Rue0612/ruvi-media/45e5eab4eac7548512213ed7efb814a378aa8f16/ruvi/list-details/list.png)

### With cards

Lines that belong together are a card, one block with a bar at its left ([0142](../decisions/0142-a-list-can-have-cards-that-are-read-first.md)). The chosen one has the color of a selected row on all its lines. The bar of one that waits for you has the color of what needs you, also when it is chosen. A key that answers a card works only after all of it was on the screen for `question_delay`. A longer card scrolls to what is missing when you press it, and the last row of keys says which rows show.

![Three requests and two lines that open](https://raw.githubusercontent.com/Rue0612/ruvi-media/ac2303e59ad34ab57830ef7859dc2167dd88f4f6/ruvi/view-cards/cards.png)

![Two of them are answered](https://raw.githubusercontent.com/Rue0612/ruvi-media/ac2303e59ad34ab57830ef7859dc2167dd88f4f6/ruvi/view-cards/marked.png)

![A card taller than the window](https://raw.githubusercontent.com/Rue0612/ruvi-media/ac2303e59ad34ab57830ef7859dc2167dd88f4f6/ruvi/view-cards/long.png)

![In a theme with full blocks of color](https://raw.githubusercontent.com/Rue0612/ruvi-media/ac2303e59ad34ab57830ef7859dc2167dd88f4f6/ruvi/view-cards/blocks.png)

### With a text field

The field is a darker panel under its label. It has the keyboard first, and the keys change with it. A mask hides the text. The text is underlined, a long one scrolls sideways, and the thin bar on the left shows that the field has the keys.

![A field with a code](https://raw.githubusercontent.com/Rue0612/ruvi-media/3431a7ebb01938e580ec5c0dcff3b6806cb59631/ruvi/stitch-20261230-fixes/field-focused.png)

### Side and bottom panels

The same box along an edge, as tall or as wide as asked. The code beside it isn't dimmed.

![A panel on the right](https://raw.githubusercontent.com/Rue0612/ruvi-media/d0fd104c66483b26166e5c1a15d59b29010aad4b/ruvi/one-look/plugin-windows/panel.png)

### Home screen

What the plugin named by `home` draws when Ruvi starts with no file. It fills the editor's area, with its lines centered, no box, title or keys, and never takes the keyboard. It goes away for good when a file opens, the text changes or Insert starts.

![The home screen of ruvi-home](https://raw.githubusercontent.com/Rue0612/ruvi-media/a7da5d9a97d50e91b8167a2806aee2a9177d4b56/ruvi/screens-main-command-messages-2/home.png)

A plugin can instead open a home tab, a start screen with a text box that Ruvi draws (`:help plugin-api`). It isn't pictured here.

### Little room

- When the title and the plugin's name don't fit in one row, the name goes under the title.
- Under 12 rows, there are no empty rows between the parts.
- Keys take as many rows as they need, but one row of text always shows. The row that says how to close stays.
- Under 20 columns or 7 rows, only `Too small: Esc/q closes` shows, and nothing typed goes into a field.

## Actions

The keys are fixed. The plugin's own keys are listed in the window.

| Keys | What they do |
| --- | --- |
| `j` / `k`, arrows, `<C-n>` / `<C-p>`, wheel | Move between choices, or scroll a text |
| `<C-d>` / `<C-u>`, `<PageDown>` / `<PageUp>`, `g` / `G` | Move further |
| Click on a choice | Take it, as `<CR>` does |
| `y`, or a click on the text | Copy the line the window offers, if it has one |
| `<Tab>` | Between the field and the choices |
| `q` / `<Esc>` | Close |
| `:` | Close and open the command line, unless the window has a text field or a key `:` of its own |

## Colors

| What | Theme key |
| --- | --- |
| Box | `dialog_bg`, or `float_bg` mixed with `fg` |
| Title, text | `float_fg` |
| Bar | `gutter_fg` |
| Selected row and its bar | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)), `float_border_fg` |
| Card | `dialog_bg`, or what stands for it, mixed with `fg` |
| Bar of a card that waits for you | `map_waiting_bg`, or `plugin_warn_fg` |
| Field | `float_bg` |
| Keys | `dialog_key_fg` |
| The plugin's name, what a key does, which choices show, the rule over a detail | `plugin_muted_fg` |
| Text to copy, once copied | `plugin_accent_fg`, `visual_bg` |
| Styles a plugin names | `plugin_*_fg` |

## Idea or terminal

Any front end keeps the plugin's name written by Ruvi, styles instead of colors, the selected row without a mark, and one layout for drawing and clicking. Sizes in percent of the screen and lines laid out in cells are the terminal's.

## Choices

- One look: [0099](../decisions/0099-one-look-for-every-box.md)
- A plugin is told the room of its view: [0076](../decisions/0076-a-plugin-is-told-the-room-of-its-view.md)
- A text field: [0098](../decisions/0098-a-plugins-window-can-have-a-text-field.md)
- Text to copy: [0102](../decisions/0102-the-user-copies-text-from-a-plugins-window.md)
- More about the chosen line: [0120](../decisions/0120-a-list-shows-more-about-its-line.md)
- Cards, and keys that wait until one was read: [0142](../decisions/0142-a-list-can-have-cards-that-are-read-first.md)
- What a plugin hears when a text was read: [0154](../decisions/0154-a-window-says-when-its-text-was-read.md)
- The home screen is a plugin: [0019](../decisions/0019-home-screen-is-a-plugin.md), and a home you write in: [0041](../decisions/0041-a-home-tab-you-write-in.md)
