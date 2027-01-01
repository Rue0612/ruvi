# List of pull requests

`:github pulls` shows the open pull requests of the project in a tab of their own. The plugin `ruvi-github` brings the list, and Ruvi draws it. Keys and limits: `:help pull-requests`. Pictures: default theme, 100×28 cells, with real pull requests, some of them already closed.

## What it is for

To pick what to read next. A card opens on the map of [Reading a pull request](read-pull-request.md).

## States

### 1. Asking

The tab opens at once, with the name of the repository and `Asking GitHub…`.

### 2. The list

At the top, the plugin, the repository and the filters, each with how many it has. It starts on `Ready`: neither drafts nor from a program. Each card has:

- the number and the title, and when it last changed;
- who opened it and into which branch, which stands out when it is not the default one. Under `All` it also says `draft` or `bot`;
- `explained` and in how many steps, when its author [explains it](read-pull-request.md);
- `not opened yet`, or how many files (or steps) look good, need a change and wait. After new commits it says so.

Below the cards: how many more there are, how old the list is, and whether it was read with a sign-in.

![The list](https://raw.githubusercontent.com/Rue0612/ruvi-media/ad032106c5aeb83e79a1a0c07fb2ae33df90c020/ruvi/list-pull-requests/2027-01/1-list.png)

### 3. Opened

`<CR>` opens the map, with the title and the base from the list:

![A pull request of the list](https://raw.githubusercontent.com/Rue0612/ruvi-media/ad032106c5aeb83e79a1a0c07fb2ae33df90c020/ruvi/list-pull-requests/2027-01/2-map.png)

### 4. Refused by GitHub

When a refresh fails, the cards stay and the line below them says why. The first time, the reason takes the place of the cards.

![A refresh that failed](https://raw.githubusercontent.com/Rue0612/ruvi-media/ad032106c5aeb83e79a1a0c07fb2ae33df90c020/ruvi/list-pull-requests/2027-01/4-limit.png)

### 5. Empty

A filter with nothing says so in words, such as `No drafts`.

## Actions

Names are for `[keymaps.pull_requests]`.

| Action | Default key |
| --- | --- |
| `pull_requests.next`, `pull_requests.prev` | `j` or `<Down>`, `k` or `<Up>` |
| `pull_requests.first`, `pull_requests.last` | `gg`, `G` |
| `pull_requests.review` | `<CR>` |
| `pull_requests.open_page` | `o` |
| `pull_requests.refresh` | `r` |
| `pull_requests.next_filter`, `pull_requests.prev_filter` | `<Tab>`, `<S-Tab>` |
| `pull_requests.close` | `q` |

A click selects a card or a filter, and the wheel moves the selection.

## Colors

| On screen | Theme key |
| --- | --- |
| Card | a mix of `dialog_bg` and `float_fg`, as in the windows of plugins ([0142](../decisions/0142-a-list-can-have-cards-that-are-read-first.md)) |
| The selected card: one block, with one color for its text | `dialog_selected_bg`, `dialog_selected_fg` |
| Heading | The color of text |
| Number | `dialog_key_fg` |
| A branch that is not the default one, which is also said in words, and files that wait | `plugin_warn_fg` |
| `explained`, files or steps that look good, that need a change | `plugin_ok_fg`, `plugin_error_fg` |
| Author, age and the line below | `plugin_muted_fg` |

## Idea or terminal

**Keep in any front end:**

- The base is on every card.
- The name of the plugin is on the screen: the titles come from it.
- Nothing is asked of GitHub without the user.
- Invisible characters show as their codes.

**Only because of the terminal:** cards of three rows, and the keys in a bar at the bottom.

## Choices

| Decided | Record |
| --- | --- |
| The plugin lists, and Ruvi draws and gets the code | [0092](../decisions/0092-a-plugin-lists-and-ruvi-draws-pull-requests.md) |
