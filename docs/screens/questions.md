# Questions and the box they are in

The standard dialog, and the box that every other screen is moving to ([0099](../decisions/0099-one-look-for-every-box.md)). Pictures: Ruvi 0.3.3 with that change, the `catppuccin-mocha` theme, 100×28 cells, without a Nerd Font, in a terminal window frame.

## What it is for

To ask you something before Ruvi or a plugin goes on. The kind of question shows before you read it.

## States

### Ordinary

A gray bar, the title, the question, one answer per row and the keys. The code behind is dimmed.

![Save changes?](https://raw.githubusercontent.com/Rue0612/ruvi-media/d6eff46b332aa2c8f333fc460d0b748686f5f023/ruvi/one-look/save.png)

### Asked by a plugin

Ruvi writes the plugin's name at the right end of the title's row, so a plugin can't pose as Ruvi. The title is cut or wrapped before the name is. A plugin says with `kind` when its question asks for a permission or can't be undone, and it then looks like the next two.

![A plugin's question](https://raw.githubusercontent.com/Rue0612/ruvi-media/d6eff46b332aa2c8f333fc460d0b748686f5f023/ruvi/one-look/plugin.png)

### Asks for a permission

The bar and title have the warning color, and the title starts with `▲`.

![Trust this folder?](https://raw.githubusercontent.com/Rue0612/ruvi-media/d6eff46b332aa2c8f333fc460d0b748686f5f023/ruvi/one-look/trust.png)

The question about the libraries that `gd` opens has "Don't allow" chosen from the start ([decision 0136](../decisions/0136-a-server-answers-in-the-libraries-it-names.md)).

![Let the server read libraries?](https://raw.githubusercontent.com/Rue0612/ruvi-media/c4db5b6c2369beb2fe24b1e5151836ca2137d86f/ruvi/library-question/question.png)

`gx` asks before a page opens in the browser. "Open" is chosen from the start, as the user has just asked for it ([decision 0143](../decisions/0143-gx-asks-before-it-opens-a-page.md)). When a plugin asks, "Don't open" is. "Copy the address" opens nothing and says in the message line what was copied ([decision 0149](../decisions/0149-the-question-copies-the-address.md)).

![Open this page in your browser?](https://raw.githubusercontent.com/Rue0612/ruvi-media/2279df8c9a2b1a72efec8c1d7e0288406271557e/ruvi/copy-page-address/2-gx.png)

![The same question from a plugin](https://raw.githubusercontent.com/Rue0612/ruvi-media/2279df8c9a2b1a72efec8c1d7e0288406271557e/ruvi/copy-page-address/1-plugin.png)

### Can't be undone

The error color, `▲`, and the words `Can't be undone` before the question.

![File changed on disk](https://raw.githubusercontent.com/Rue0612/ruvi-media/d6eff46b332aa2c8f333fc460d0b748686f5f023/ruvi/one-look/overwrite.png)

### Longer than the screen

The row between question and answers says how many more lines there are, and which key goes on. The answers are muted until the last line was on the screen ([0036](../decisions/0036-long-questions-scroll.md)). Before that only cancelling works, and the answers that Ruvi knows to change nothing, which are not muted ([0164](../decisions/0164-the-user-edits-the-text-of-a-pull-request.md)). The keys that read never move the selection ([0163](../decisions/0163-reading-a-question-selects-nothing.md)). A small screen drops the empty rows first, then the keys.

![A question that goes on](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/start.png)

### Right-click menu

The same box without a title or keys, at the pointer or the cursor: [its own page](context-menu.md).

### In the chat

A plugin's question can be asked in a block of its chat instead ([0045](../decisions/0045-questions-in-the-chat.md)). It has the block's look, across the whole chat: the title, an empty row, the text, each key before its answer, and the keys. A permission that waits has the warning bar and `▲`; an ordinary question is gray. The chosen answer's whole row is filled, and a click anywhere on it answers. The selected message has another background, and a plain one (the agent's text, a tool) also gets a bar; no block has a marker.

![Permission in the chat](https://raw.githubusercontent.com/Rue0612/ruvi-media/598ccafde9256066577bf32dd6b173a83c411c03/ruvi/map-menu-progress/chat-permission.png)

![Question in the chat](https://raw.githubusercontent.com/Rue0612/ruvi-media/598ccafde9256066577bf32dd6b173a83c411c03/ruvi/map-menu-progress/chat-question.png)

![The other blocks](https://raw.githubusercontent.com/Rue0612/ruvi-media/598ccafde9256066577bf32dd6b173a83c411c03/ruvi/map-menu-progress/chat-rest.png)

In a narrow window a long answer takes more rows, under its own start, and the chosen one is filled on all of them. Choosing an answer scrolls until it is on the screen. The keys keep only their names.

![A long answer on two rows](https://raw.githubusercontent.com/Rue0612/ruvi-media/0276b8f1360cfa514a504661a58dac45c28b7926/ruvi/chat-narrow/after.png)

![The chosen answer on two rows](https://raw.githubusercontent.com/Rue0612/ruvi-media/0276b8f1360cfa514a504661a58dac45c28b7926/ruvi/chat-narrow/choosing.png)

A question whose start wasn't on the screen says so, and takes no answer yet.

![Read it all](https://raw.githubusercontent.com/Rue0612/ruvi-media/0276b8f1360cfa514a504661a58dac45c28b7926/ruvi/chat-narrow/unread.png)

With fewer than 8 cells for an answer that needs more, it says `Widen` and takes none.

![Too narrow](https://raw.githubusercontent.com/Rue0612/ruvi-media/0276b8f1360cfa514a504661a58dac45c28b7926/ruvi/chat-narrow/too-narrow.png)

### Card menu on the map

What the selected card of a map can do (`map.actions`, `a`): the card's title, then each key before its action, under the card or above it. A heading has a line after it. The screen behind isn't dimmed. A menu taller than the map scrolls with its selection, and the title's row says `1–10 of 24`.

![Card menu](https://raw.githubusercontent.com/Rue0612/ruvi-media/598ccafde9256066577bf32dd6b173a83c411c03/ruvi/map-menu-progress/card-menu-no-marker.png)

### Progress window

What language servers are doing, in the bottom right corner: no title and no keys, as it never takes the keyboard. Each server's name has a spinner, or `✔` when its work is done, over one row per job. When it is too tall, the oldest rows leave first. Colors: `progress_title_fg`, `progress_icon_fg`, `progress_running_fg`, `progress_done_fg`.

![Progress window](https://raw.githubusercontent.com/Rue0612/ruvi-media/c3513f0ad095bab25e520594c4be3e083d08deb0/ruvi/map-menu-progress/progress.png)

## Actions

The keys are fixed, except the approve key: `[keymaps.dialog]`, `y` by default. `:help config` lists them. A click anywhere on an answer's row chooses it. In the card menu, a key or `<CR>` runs an action, `j` and `k` move, `Esc` closes, and a click on a row runs it.

## Colors

| What | Theme key |
| --- | --- |
| Box | `dialog_bg`, or `float_bg` mixed with `fg` |
| Text and ordinary title | `float_fg` |
| Bar of an ordinary box | `gutter_fg` |
| Bar and title: permission, can't be undone | `plugin_warn_fg`, `plugin_error_fg` |
| Selected row and its bar | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)), `float_border_fg` |
| Letters and keys | `dialog_key_fg` |
| Who asks, what a key does, answers that wait | `plugin_muted_fg` |
| Which lines are shown | `more_msg_fg` |

## Idea or terminal

Any front end keeps the kinds with a sign besides the color, the plugin's name written by Ruvi, letters first, the cancel answer selected where a yes is risky, and answers that wait for the last line. The bar made of a character, the block cursor on the selected letter and whole rows as spacing are the terminal's.

## Choices

- One look: [0099](../decisions/0099-one-look-for-every-box.md)
- Questions wait until you stop typing: [0044](../decisions/0044-questions-wait-for-typing.md)
- One approve key: [0058](../decisions/0058-one-approve-key.md)

## Not built yet

- The debugger's windows and the boxes of the review map still have their old look.
