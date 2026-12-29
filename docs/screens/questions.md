# Questions and the box they are in

The standard dialog, and the box that every other screen is moving to ([0099](../decisions/0099-one-look-for-every-box.md)). Pictures: Ruvi 0.3.3 with that change, default theme, 100×28 cells, without a Nerd Font, in a terminal window frame.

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

### Can't be undone

The error color, `▲`, and the words `Can't be undone` before the question.

![File changed on disk](https://raw.githubusercontent.com/Rue0612/ruvi-media/d6eff46b332aa2c8f333fc460d0b748686f5f023/ruvi/one-look/overwrite.png)

### Longer than the screen

The rows between question and answers say `Lines 1-10 of 20`. The answers are muted until the last line was on the screen; only cancelling works before ([0036](../decisions/0036-long-questions-scroll.md)). A small screen drops the empty rows first, then the keys.

### Right-click menu

The same box without a title or keys, at the pointer. The screen behind isn't dimmed. A line with a name separates groups.

![Right-click menu](https://raw.githubusercontent.com/Rue0612/ruvi-media/d6eff46b332aa2c8f333fc460d0b748686f5f023/ruvi/one-look/menu.png)

## Actions

The keys are fixed, except the approve key: `[keymaps.dialog]`, `y` by default. `:help config` lists them. A click anywhere on an answer's row chooses it.

## Colors

| What | Theme key |
| --- | --- |
| Box | `float_bg` mixed with `fg` |
| Text and ordinary title | `float_fg` |
| Bar of an ordinary box | `gutter_fg` |
| Bar and title: permission, can't be undone | `plugin_warn_fg`, `plugin_error_fg` |
| Selected row and its bar | `dialog_selected_bg`, `float_border_fg` |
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

- The other screens still have their old boxes.
