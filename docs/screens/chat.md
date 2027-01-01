# Chat of a plugin

A conversation in its own tab, such as the harness's. The plugin sends typed blocks of plain text; Ruvi draws them and the text box under them. Pictures: the theme `ruvi-dark`, 92×24 cells, without a Nerd Font, in a terminal window frame. The plugin in them is a stand-in, not the harness.

## What it is for

To talk with an agent, or about a project, and to see and answer what waits for you.

## States

### Following

New blocks show at the end until you move. A last block taller than the window is read row by row, and the chat follows again once its end is on the screen. Your messages, reviews, questions and permission asks are panels with a bar. The agent's text, tools and turn ends start with a mark. The selected block has its own background.

### With a subject

The plugin can say what your next messages are about, such as a goal of the project. It is one line over the text box: `About`, a short label, the name, and at the right the key that drops it with what that does. It stays after you send.

![The line over the text box](https://raw.githubusercontent.com/Rue0612/ruvi-media/8808752293766719e3700ee942fc0c73aa4fc625/ruvi/chat-subject/dark-line.png)

### A message with its subject

The message keeps its subject on one line over its text.

![A message sent about a goal](https://raw.githubusercontent.com/Rue0612/ruvi-media/8808752293766719e3700ee942fc0c73aa4fc625/ruvi/chat-subject/dark-sent.png)

### The subject dropped

The line goes away and leaves its row to the chat. Earlier messages keep theirs.

![After Backspace in the empty box](https://raw.githubusercontent.com/Rue0612/ruvi-media/8808752293766719e3700ee942fc0c73aa4fc625/ruvi/chat-subject/dark-dropped.png)

### With images

In a chat that takes images, each one that goes has a line under the text. After them, one line for each image that the text names and that can't go, with the reason. Three reasons show; then only how many more there are. Sending still works, without those images.

![One image goes and four don't](https://raw.githubusercontent.com/Rue0612/ruvi-media/664bc6cafd728db7397609c4db92b4e8af44fc80/ruvi/image-why-not/named.png)

### No image to paste

`<C-v>` found no image to paste. The message line says why, in the words of the clipboard program when it gives any.

![The clipboard program isn't installed](https://raw.githubusercontent.com/Rue0612/ruvi-media/664bc6cafd728db7397609c4db92b4e8af44fc80/ruvi/image-why-not/no-program.png)

### Little room

The key goes first. Then the name is cut, with `…`.

![The line in 50 columns](https://raw.githubusercontent.com/Rue0612/ruvi-media/8808752293766719e3700ee942fc0c73aa4fc625/ruvi/chat-subject/dark-narrow.png)

## Actions

The keys that move over messages are in `[keymaps.chat]`, listed in `:help harness-chat`. The ones of the text box are fixed, except the one that pastes an image:

| Keys | What they do |
| --- | --- |
| `<CR>` | Send |
| `<C-v>` | Paste the copied image (`[images] paste_key`) |
| `<BS>`, `<C-h>` in the empty box | Drop the subject. A key held to delete the text stops there |
| `<Esc>` | Leave the box |

## Colors

| What | Theme key |
| --- | --- |
| Line of the subject | `transcript_panel_bg`, or `float_bg` mixed with `fg`, as the panels |
| Its bar and label | `plugin_accent_fg` |
| Its name | `fg` over the box, `plugin_muted_fg` in a message |
| `Backspace` | `plugin_key_fg` |
| `About`, and what the key does | `plugin_muted_fg` |
| Text box | `float_bg`, `float_fg` |
| Images that go | `plugin_muted_fg` |
| Images that can't go | `plugin_warn_fg` |
| Bar of your messages | `plugin_info_fg` |

## Idea or terminal

Any front end keeps the subject beside the text box, before the message is sent, and in the message afterwards. A graphical one can have a button in place of `Backspace`. Telling a held key by the time between presses is the terminal's: another front end may know it.

## Choices

- Blocks, modes and what waits: [0032](../decisions/0032-harness-chat-blocks-modes-pending.md)
- The text box: [0022](../decisions/0022-docked-tab-input-and-transcript.md)
- Images: [0060](../decisions/0060-images-in-a-plugin-chat.md)
- Tasks as lines: [0114](../decisions/0114-a-chat-shows-tasks-as-lines.md)
- The subject: [0141](../decisions/0141-the-chat-has-a-subject.md)

## Not built yet

The harness doesn't send a subject yet. This page has no pictures of questions, tasks and image cards in the chat.
