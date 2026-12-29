# Board

A map of cards seen as columns. A plugin sends the cards; Ruvi draws them and does the moving. Pictures: the default theme, 133×33 cells (88×28 for the narrow one), in a terminal window frame, with a stand-in plugin and example data.

## What it is for

To see where each thing stands: what waits, what is being done, what needs you. The map of the same cards shows what depends on what.

## States

A column for each state, also an empty one, with its name and number of cards. The selected card has another background.

![A board with five columns](https://raw.githubusercontent.com/Rue0612/ruvi-media/7fcacc13b5d4b87920b29997e85289627238eab4/ruvi/map-board/board.png)

`m` shows the map of the same cards, on the same card. The first line names both views.

![The map of the same cards](https://raw.githubusercontent.com/Rue0612/ruvi-media/7fcacc13b5d4b87920b29997e85289627238eab4/ruvi/map-board/map.png)

`a` opens the menu of a card, as on the map.

![The menu of a card](https://raw.githubusercontent.com/Rue0612/ruvi-media/7fcacc13b5d4b87920b29997e85289627238eab4/ruvi/map-board/actions.png)

| State | On screen |
| --- | --- |
| Narrow window | As many columns of 20 cells or more as fit; the others on the first line with their number (`Done 1 ▸`) |
| Long column | The headings stay; the line under each says how many cards are above and below (`▴ 2 ▾ 3`) |
| Empty column | Its heading, with 0 |
| Only a board | The first line names no views |

![A narrow window](https://raw.githubusercontent.com/Rue0612/ruvi-media/7fcacc13b5d4b87920b29997e85289627238eab4/ruvi/map-board/narrow.png)

![A long column](https://raw.githubusercontent.com/Rue0612/ruvi-media/7fcacc13b5d4b87920b29997e85289627238eab4/ruvi/map-board/long-column.png)

## Actions

| Action | Default key |
| --- | --- |
| `map.board` | `b`: the map as a board |
| `review.toggle_map` | `m`: the board as a map |
| `map.select_down`, `map.select_up` | `j`, `k`: along the column |
| `map.select_left`, `map.select_right` | `h`, `l`: the nearest card of the next column that has one |
| `map.whole`, `map.next_node`, `map.prev_node` | `gg`, `]n`, `[n` |
| `map.enter`, `map.actions`, `map.back` | `<CR>`, `a`, `q` |

A click selects a card or a view, a right click opens the card's menu, and dragging an empty space moves the board. A card can have keys of its own.

## Colors

| On screen | Theme key |
| --- | --- |
| Card, selected card or view | `map_node_bg`, `map_selected_bg` |
| Bar of a card, text with a style, heading with a style | The color of that style |
| Counts, names not in use, a card's label | `plugin_muted_fg` |
| Line under a heading | `indent_scope_fg` |
| Keys | `plugin_key_fg` |
| What is off the screen | The color of `ok` |

## Idea or terminal

- **Keep:** the same cards as the map and the selected one kept between the two; the count in each heading; what is off the screen is always said.
- **Only the terminal:** columns that share the width in whole cells, and one card per row of a column.

## Choices

- A third layout of the map, not a screen of its own: [0107](../decisions/0107-a-map-can-be-a-board.md), on top of [0042](../decisions/0042-one-map-two-layouts.md).

## Not built yet

- A column that scrolls alone: in a long one, the others scroll with it.
- Moving a card with the mouse or a key. The plugin decides the column of each card.
