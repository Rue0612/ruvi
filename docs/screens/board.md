# A map of cards, its board and its timeline

The same cards seen three ways. A plugin sends them once; Ruvi draws them and does the moving. Pictures: the `catppuccin-mocha` theme, 88×26 cells (60×20 for the narrow one), in a terminal window frame, with a stand-in plugin and example data.

## What it is for

One question for each view of the same work. The map: what belongs to what, such as the tasks of each team. The board: where each thing stands. The timeline: what comes first.

## States

`Tab` goes from one view to the next, on the same card. The first line names them, and the cards move to their new places.

![Going through the views, into a team, to the card that needs you and out](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/movement.gif)

![The map](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/teams.png)

![The board](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/board.png)

On the timeline, an arrow goes from a card to the one that can only start after it.

![The timeline](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/timeline.png)

A timeline can have folders, such as the versions of a project. The line under them meets the open one, and only its cards show: what is left to do, each to the right of what it waits for.

![The open version](https://raw.githubusercontent.com/Rue0612/ruvi-media/11e35d907f2740eed245f75771dc72ecd6fc7e82/ruvi/timeline-folders/version.png)

Opening another folder puts the cards in theirs and takes the new ones out.

![Going along the folders, and through the views](https://raw.githubusercontent.com/Rue0612/ruvi-media/11e35d907f2740eed245f75771dc72ecd6fc7e82/ruvi/timeline-folders/folders.gif)

A folder whose cards have no stage lists them: decisions, or a version that is done.

![The decisions](https://raw.githubusercontent.com/Rue0612/ruvi-media/11e35d907f2740eed245f75771dc72ecd6fc7e82/ruvi/timeline-folders/decisions.png)

![A version that is done](https://raw.githubusercontent.com/Rue0612/ruvi-media/11e35d907f2740eed245f75771dc72ecd6fc7e82/ruvi/timeline-folders/done.png)

A card can open its own map. The first line then shows the way to it, and the other two views show only its cards.

![Inside a team](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/inside.png)

A map can be an open folder that fills the tab, with its cards in rows. The project is one, with its teams as folders in it. A team opened is another, with a line for each goal. The plugin's choice, for each map ([0140](../decisions/0140-a-map-can-be-an-open-folder.md)). These pictures have a theme with `map_blocks`, dark and light, and 100×27 cells.

![A project with its teams](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/dark-project-with-teams.png)

![A team opened](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/dark-team.png)

![A team opened, in a light theme](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/light-team.png)

The team's folder grows out of its card, over the project, and shrinks back into it.

![A team growing into its folder, and back](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/dark-open.gif)

A project without teams has its agents in its folder.

![A project without teams](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/dark-project.png)

Several open folders can stay on the screen, such as the projects that are open ([0145](../decisions/0145-open-folders-stay-side-by-side.md)). One shows its cards. The others are tabs over it, or closed folders beside it: `map_folders_layout`.

![Four projects, as tabs](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-tabs-open.png)

![The same, side by side](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-side-open.png)

![The same, in a light theme](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/light-tabs-open.png)

The cards go into their tab and the others come out of theirs. A team fills the tab, and `-` brings the projects back.

![Going along the projects, into a team and out, with tabs](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-tabs.gif)

![The same, side by side](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-side.gif)

`▲ 1 needs you` counts the cards that wait for the user on every map. `Ctrl-n` goes to the next one, here from one team to another.

![The card that needs you, in another team](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/needs-you.png)

`a` opens the menu of a card.

![The menu of a card](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/actions.png)

| State | On screen |
| --- | --- |
| Narrow window | As many columns of 20 cells or more as fit; the others over the headings with their number (`Done 1 ▸`). The first line shortens the count of what waits (`▲ 1`), and names only the view on screen |
| Long column | The headings stay; the line under each says how many cards are above and below (`▴ 2 ▾ 3`) |
| Empty column | Its heading, with 0 |
| Narrow window, folders | As many of 12 cells or more as fit, the open one among them; the others are named over them (`Decisions ▸`) |
| Low window, folders | Under 18 rows, only their tab and title |
| Folder selected | It is filled as a selected card, and `<CR>` goes to its first card |
| Card in an open folder that waits | One block in the color of what waits, with its bar in that color too, after a gap. Selected: as any card, with the same bar |
| Heading of an open folder | A line of text. What waits on it, such as a plan, is a block after the text. Selected: the whole line is filled, and its bar goes on beside its cards |
| Open folder selected | Only its first row is filled |
| Narrow window, open folder | Fewer cards side by side, of 28 cells or more, so that a name fits beside its state; one alone takes the whole row; a heading loses its bar, then the end of its line, never what waits |
| Low window, open folder | It scrolls as a whole. The heading of the selected card stays with it when both fit |
| Empty open folder | Its tab and title; the folder is selected if it can do something |
| One of several open folders selected | Its tab is filled, or its first row when they are side by side |
| Narrow window, several open folders | Under 80 columns, always tabs. As many of 16 cells or more as fit, the open one among them; the others are named over them. A text that has no room is left out whole |
| Low window, several open folders | The tabs stay and the cards scroll under them. In a column, those that don't fit are named over it |
| Several open folders, one closes while the user is in it | The outer map, on its folder |
| `<CR>` on a goal, on the board or the timeline | The folder of its team, on the first of its agents that waits, or else the first |
| Only one view | The first line names none |
| Nothing waits | The first line doesn't say so; `Ctrl-n` answers "Nothing here waits for you" |
| On the way to another view | Each card is its box and its title. `map_transition_duration` is how long it takes. With `0`, or `map_smooth_scroll = false`, they are at once in their places |

![A narrow window](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/narrow.png)

![A goal selected](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/dark-goal.png)

![A selected card that waits](https://raw.githubusercontent.com/Rue0612/ruvi-media/34e81c75cba3ff3eabc8c36949124307e29b0a72/ruvi/open-folder-in-project/dark-waits.png)

![An open folder in a narrow window](https://raw.githubusercontent.com/Rue0612/ruvi-media/879e9c89ed37819172162d10d5bd3069a885b91b/ruvi/open-folder-narrow/dark-narrow.png)

![Several open folders in a narrow window](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-tabs-narrow-end.png)

![A project selected, as a tab](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-tabs-next.png)

![A project selected, side by side](https://raw.githubusercontent.com/Rue0612/ruvi-media/08b93651ebb078e6e12d0c60ca2818c16d2139a3/ruvi/open-folders-together/dark-side-next.png)

![Folders in a narrow window](https://raw.githubusercontent.com/Rue0612/ruvi-media/11e35d907f2740eed245f75771dc72ecd6fc7e82/ruvi/timeline-folders/narrow.png)

![Folders in a low window](https://raw.githubusercontent.com/Rue0612/ruvi-media/11e35d907f2740eed245f75771dc72ecd6fc7e82/ruvi/timeline-folders/short.png)

![A long column](https://raw.githubusercontent.com/Rue0612/ruvi-media/9eb168a3f6d08bb6ab797e06584f1db7e9aba083/ruvi/three-views/long-column.png)

## Actions

| Action | Default key |
| --- | --- |
| `map.next_filter`, `map.prev_filter` | `<Tab>`, `<S-Tab>`: the next or previous view |
| `map.next_waiting` | `<C-n>`: the next card that waits for the user |
| `review.toggle_map` | `m`: to the plugin's chat |
| `map.select_down`, `map.select_up` | `j`, `k`: along the column |
| `map.select_left`, `map.select_right` | `h`, `l`: the nearest card of the next column that has one |
| `map.select_up`, `map.up` | `k` from the top card, `-` from any: to its folder |
| `map.select_left`, `map.select_right`, on a folder | `h`, `l`: open the one before or after it |
| `map.select_up`, in an open folder | `k` from the first row: to the folder, when it can do something |
| `map.select_left`, `map.select_right`, on one of several open folders | `h`, `l`: open the one before or after it |
| `map.whole`, `map.next_node`, `map.prev_node` | `gg`, `]n`, `[n` |
| `map.enter`, `map.up` | `<CR>`, `-`: into the map of a card, and out |
| `map.actions`, `map.back` | `a`, `q` |

A click selects a card or a view, a right click opens the card's menu, and dragging an empty space moves the view. A card can have keys of its own.

## Colors

| On screen | Theme key |
| --- | --- |
| Card, selected card or view | `map_node_bg`, `map_selected_bg` |
| Bar of a card, text with a style, heading with a style | The color of that style |
| Counts, names not in use, a card's label | `plugin_muted_fg` |
| Line under a heading | `indent_scope_fg` |
| Keys | `plugin_key_fg` |
| `▲ 2 needs you` | The color of `warn` |
| Line under the folders, arrow of the timeline | The color of `accent` |
| What is off the screen | The color of `ok` |

A theme with `map_blocks = true` draws the same cards as flat blocks ([0129](../decisions/0129-a-strong-color-on-a-map-needs-you.md)), so that a strong color means that something needs you. These differ:

| On screen | Theme key |
| --- | --- |
| Card that waits, `▲ 2 need you` | `map_waiting_bg`, or the color of `warn` |
| Selected card: all of it but its bar | `map_selected_bg`, `map_selected_fg` |
| Text of any other card | `fg` for its title and what warns, which is bold; `plugin_muted_fg` for the rest |
| Heading, and the line beside it | The color of its style |
| View on screen | `cursorline_bg` |
| Tab and line of an open folder | The color of its style, `map_group_fg` without one |
| Closed folder, as a tab or in a column | `map_node_bg`. Without `map_blocks`, one in a column: `bg` tinted with the folder's color |
| Ground of an open folder | Halfway from `bg` to `map_node_bg`. Without `map_blocks`: `bg` tinted with the folder's color |

![The board as blocks](https://raw.githubusercontent.com/Rue0612/ruvi-media/d613c36dd0d0ee9295b0ec59b2ac34ac3939e31f/ruvi/map-blocks/board.png)

![The timeline as blocks](https://raw.githubusercontent.com/Rue0612/ruvi-media/d613c36dd0d0ee9295b0ec59b2ac34ac3939e31f/ruvi/map-blocks/timeline.png)

## Idea or terminal

- **Keep:** the same cards in every view and the selected one kept; that they move there, and that it can be turned off; the count in each heading; what waits for the user and what is off the screen are always said.
- **Only the terminal:** columns that share the width in whole cells, one card per row of a column, and cards that move by whole cells.

## Choices

- A map that is one open folder: [0140](../decisions/0140-a-map-can-be-an-open-folder.md).
- Several of them on one map, and both layouts: [0145](../decisions/0145-open-folders-stay-side-by-side.md).
- Three views of one flow, and why `Tab`: [0116](../decisions/0116-one-flow-seen-three-ways.md).
- Cards as flat blocks, and what a strong color means: [0129](../decisions/0129-a-strong-color-on-a-map-needs-you.md).
- A layout of the map, not a screen of its own: [0107](../decisions/0107-a-map-can-be-a-board.md), on top of [0042](../decisions/0042-one-map-two-layouts.md).

## Not built yet

- A column that scrolls alone: in a long one, the others scroll with it.
- Moving a card with the mouse or a key. The plugin decides the column of each card.
- Several open folders on one map.
- The cards don't move between the chat and the project.
