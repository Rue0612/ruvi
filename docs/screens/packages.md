# Packages

`:packages` shows what Ruvi has installed (grammars, language servers and plugins) and updates, removes and rolls back. Pictures: the `catppuccin-mocha` theme, 100×28 cells, without a Nerd Font, in a terminal window frame.

## What it is for

To see and manage what Ruvi installed without leaving it. It is not a store: what you could install is not listed.

## States

A row for each language, with its syntax and its server, then the plugins. The details of the selected row are beside the list.

![The packages screen with the details](https://raw.githubusercontent.com/Rue0612/ruvi-media/0e5f363668cf70ed6ba57dcae82f70be30932897/ruvi/packages-screen/details.png)

With the details hidden, the window is only as wide as the list, and the key line carries the keys the panel had.

![The packages screen with the details hidden](https://raw.githubusercontent.com/Rue0612/ruvi-media/0e5f363668cf70ed6ba57dcae82f70be30932897/ruvi/packages-screen/hidden.png)

| State | On screen |
| --- | --- |
| Reading | `Reading packages...` beside the title |
| Nothing installed | A text that says how to install a language |
| Working | `Working: …` where the keys are |
| Asking | The question where the keys are, with `[y] confirm, [n/Enter/Esc] cancel` |
| Message or failure | It takes the place of the keys |
| Narrow window | The details go under the list; with too few rows they are left out |

A mark says where each package stands: `✓` installed or found in PATH, `↑` update available, `·` not installed or no build here, `✗` failed, `?` not in the catalog or not in `config.toml`.

A language or a plugin is listed when one of its packages is installed, found in PATH, asked for by `config.toml`, failed, or was removed since the screen was opened.

With too few rows for the list and the details together, `<Tab>` gives the details the whole window, and `<Tab>` again goes back to the list.

![The details in the whole window of a short terminal](https://raw.githubusercontent.com/Rue0612/ruvi-media/ca62c63929a1da6e3cef564f469e08ec0803e1c7/ruvi/stitch-20261230/546-depois-2.png)

## Actions

The command is `packages.open` (`:packages`). The keys inside are fixed.

| Keys | What they do |
| --- | --- |
| `j` / `k`, arrows, `<C-n>` / `<C-p>`, `g` / `G`, wheel | Move |
| Left click on a row | Select it |
| `<Tab>` | Hide or show the details (`packages.details` sets how it opens) |
| `i` | Install what the row lacks; it asks first for two packages |
| `u` / `U` | Update the row / everything |
| `X` | Remove the row, after a question that names each package |
| `r` | Roll back; it says which packages have no previous version |
| `/` | Filter by name, kind or state |
| `<Esc>` | Clear the filter, then the message, then close |
| `q` | Close; the work goes on |
| `:` | Close and open the command line |

## Colors

| On screen | Theme key |
| --- | --- |
| Box | The shared block: `dialog_bg`, or `float_bg` mixed with `fg`, bar in `gutter_fg` |
| Selected row | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)), bar in `float_border_fg` |
| Details panel | `float_bg`; its title in `float_title_fg` |
| Text, quiet text, keys | `float_fg`, `gutter_fg`, `dialog_key_fg` |
| Installed, update available, failed, running | `packages_ok_fg`, `packages_outdated_fg`, `packages_failed_fg`, `packages_busy_fg` |

## Idea or terminal

**Keep in any front end:**

- One row for each language, not one for each package.
- Details beside the list that can be hidden.
- A question that names every package before removing.
- A state in a mark and words, never in color alone.

**Only because of the terminal:**

- Details under the list in a narrow window.
- Keys written at the bottom.

## Choices

- Only what is installed; a store would be a plugin of its own.
- No marker on the selected row: its color and the cursor show it.
- The details start shown.

It is [decision 0101](../decisions/0101-the-packages-screen-shows-only-what-is-installed.md).

## Not built yet

- Installing a language from inside the editor, until the store exists: use `ruvi --install-grammar`, `ruvi --install-server` or `ensure_installed`.
- The plugin windows that are lists with details don't use this layout yet.
