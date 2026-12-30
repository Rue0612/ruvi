# 0099. One look for every box

Accepted, 2026-12-29.

**Decision:** every card, dialog, list and menu of Ruvi is one filled block without a border, with a thin bar on its left. A plugin's boxes get it too, since Ruvi draws them. `ruvi-tui/src/ui/block.rs` draws it, and screens move to it one at a time.
- The title is inside, and the keys that work are the last row. A box is as large as its content needs.
- Shortcut letters come first. The selected row has another background and bar, with no mark such as `❯`.
- The bar says what kind of box it is: gray for an ordinary one, the warning color and `▲` for one that asks for a permission, the error color, `▲` and the words `Can't be undone` for one that destroys something. The color is never the only sign.
- On a walkthrough's step card the bar says the kind of the step instead, beside its word (`Risk`), and the box selected on a map keeps the bar of its kind.
- A box that takes the keyboard dims the screen behind it, except the map's text box, the step card's field and the box for a new name, since you write about what is behind them.
- A message that doesn't fit on the command row has a box too, over the bottom rows and as wide as the screen. It replaces Neovim's `Press ENTER` and `-- More --`: the keys stay the same, and only the drawing differs. An error has `▲` and the error color, also on the command row.
- The question of `:s///c` takes only the status line and the command row, so it covers no text.
- The preview of a `:s` being typed is no box but a strip of the editor's own screen: it has no bar, a line with its title parts it from the file, its numbers and code are in the columns of the file, and it has the statusline's background. The rules for reading that it follows hold for every screen: [Easy to read](../screens/README.md#easy-to-read).
- Ruvi writes who asks (`Plugin <name>`) at the right end of the title's row. When both don't fit it goes on a row of its own, or first on a small screen. This replaces the `Plugin <name>: ` in front of the title from [0013](0013-plugin-api-v1-finalization.md). A title that starts with such words loses them. A plugin's windows have the name too.
- A plugin's floating window is as tall as its lines need. The height it asks for is the most it gets, and is still the room it is told ([0076](0076-a-plugin-is-told-the-room-of-its-view.md)). Its top doesn't move when lines are added.
- A screen computes where its box goes, says in a `Block` what is around the content, and draws only in the area it gets back. Clicks read the same area.

**Why:** boxes had grown apart: some with a border and some without, letters on either side, keys named or not. One look is learned once, and another front end builds it once. Without a border, a box takes less room and text never touches an edge.

**Limits:** which kind a question is, is information and not a guard: a plugin says it for its own questions with `kind` in `ui/confirm`, and one that doesn't gets an ordinary box. The plugin's name is there in every kind. A theme whose text and float background are close has a faint block.

**Rejected:**
- The bar and three backgrounds on the preview of `:s`: the user found it tight and confusing.
- A rounded border: the look of before, two more columns and rows for lines.
- A colored strip on top: heavy on small menus and lists.
- `❯` on the selected row: the color and the cursor already show it. Without colors, the row is in reverse video.
- A theme key for the block's background: it is mixed from `float_bg` and `fg`, so every theme works as it is.
