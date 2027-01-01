# The parts of a program

What is in a program and what uses what, in two views. A plugin sends the parts; Ruvi draws them and does the moving.

Pictures: the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame, with the code map of `ruvi-harness`. The names, the dots and `o organize` are the plugin's.

## What it is for

By module: what is this program made of, and what does this one part do. From above: how does this part sit among all the others.

## States

![Into a folder, a part and one that it uses, then from above and back](https://raw.githubusercontent.com/Rue0612/ruvi-media/c23a0b5e9913b7f678dba6901bf92d4b9b3451b8/ruvi/program-parts/walk.gif)

The folders come first. `<CR>` goes in, one step at a time.

![The folders](https://raw.githubusercontent.com/Rue0612/ruvi-media/c23a0b5e9913b7f678dba6901bf92d4b9b3451b8/ruvi/program-parts/folders.png)

![In a folder](https://raw.githubusercontent.com/Rue0612/ruvi-media/c23a0b5e9913b7f678dba6901bf92d4b9b3451b8/ruvi/program-parts/inside.png)

![One part, with those that use it and those it uses](https://raw.githubusercontent.com/Rue0612/ruvi-media/c23a0b5e9913b7f678dba6901bf92d4b9b3451b8/ruvi/program-parts/one-part.png)

`Tab` shows every part, on the same one.

![Every part, from above](https://raw.githubusercontent.com/Rue0612/ruvi-media/c23a0b5e9913b7f678dba6901bf92d4b9b3451b8/ruvi/program-parts/from-above.png)

| State | On screen |
| --- | --- |
| Folders | One card for each, with a tab and `/`; parts without a folder come after them |
| In a folder | The folder's tab, with its parts in it |
| One part | The part in the middle, those that use it over it with dashed lines, those it uses under it with solid ones, and its explanation beside it |
| From above | Every part in its cell; the lines of the selected one |
| Under the parts, from above | What the two kinds of line are, and how many of the linked cards are off the screen (`+3 off screen`). In a narrow window, the name of the part goes first, then these texts, and the keys stay |

## Actions

| Action | Default key |
| --- | --- |
| `map.next_filter`, `map.prev_filter` | `<Tab>`, `<S-Tab>`: the other view, on the same part |
| `map.enter`, `map.up` | `<CR>`, `-`: a step in, and out |
| `map.select_left`, `map.select_down`, `map.select_up`, `map.select_right` | `h`, `j`, `k`, `l` |
| `map.actions`, `map.back` | `a`, `q` |

A click selects a card or a view, a right click opens the card's menu, and dragging an empty space moves the view. A card can have keys of its own, also `o`.

## Colors

| On screen | Theme key |
| --- | --- |
| Card, selected card or view | `map_node_bg`, `map_selected_bg` |
| Bar of a card, a heading of the explanation | The color of its style |
| A mark on a card, and in the key that goes to the next one | The color of its style; with `map_blocks`, the color of the card's text |
| Names not in use | `plugin_muted_fg` |
| Keys | `plugin_key_fg` |

## Idea or terminal

- **Keep:** one step at a time, the kind of line that says the direction, a folder that doesn't look like a part, the same part selected in both views, and parts that stay where they were.
- **Only the terminal:** cards of whole cells, three in a row, and lines that turn at right angles.

## Choices

- Two views, and what was tried before: [0121](../decisions/0121-the-parts-of-a-program-seen-two-ways.md).
- One flow seen in several ways, and why `Tab`: [0116](../decisions/0116-one-flow-seen-three-ways.md).

## Not built yet

- Moving a part or a folder with the mouse.
