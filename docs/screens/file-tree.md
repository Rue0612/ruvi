# File tree

The files of the project, to open, create, rename and remove them. Pictures: default theme, 100×28 cells.

## What it is for

To find a file by where it is, and to change the folders without leaving Ruvi. `:help file-tree` lists every key.

## States

### 1. Browsing

A box over the dimmed editor, titled with the folder's name. Folders come first. A line runs down from each open folder to its entries. A file that differs from the last commit has a mark at the right and its name the same color.

![The tree in its box](https://raw.githubusercontent.com/Rue0612/ruvi-media/a3443a08bc9164e4bb8ca35748a69671a5dcf397/ruvi/file-tree-box-2/box.png)

### 2. Filtering

The field appears after `/` and is gone once it is cleared. It says how many entries were found, out of the project's files. The found letters are colored. It also finds what is in closed folders and shows them open; ignored files are found only in open ones.

![Filtering](https://raw.githubusercontent.com/Rue0612/ruvi-media/9d68cebd60eaa7776ec5c339ecfffddea29b210f/ruvi/file-tree-box-3/filter.png)

### 3. Writing a name

`a` and `r` write under the entries, and the keys at the foot change with what is being done.

![Creating a file](https://raw.githubusercontent.com/Rue0612/ruvi-media/a3443a08bc9164e4bb8ca35748a69671a5dcf397/ruvi/file-tree-box-2/new.png)

### 4. Moving to the trash

![Asking before the trash](https://raw.githubusercontent.com/Rue0612/ruvi-media/a3443a08bc9164e4bb8ca35748a69671a5dcf397/ruvi/file-tree-box-2/trash.png)

## Actions

| `config.toml` name | Key | What it does |
| --- | --- | --- |
| `file_tree.toggle` | `\` | Open or close |
| `file_tree.activate` | `<CR>` | Open the file or folder |
| `file_tree.create` / `rename` / `delete` | `a` / `r` / `d` | New, rename, move to the trash |
| `file_tree.filter` | `/` | Filter |
| `file_tree.close` | `q` | Close |

A click opens an entry, a right click opens its menu, and a click beside the box closes it.

## Colors

| What | Theme key |
| --- | --- |
| Box and its bar | the shared box (decision 0099) |
| Selected row | `dialog_selected_bg` |
| Filter field | `float_bg` |
| Folder names and icons | `float_title_fg`, `statusline_mode_bg` |
| File icons | the `[file_icons]` table |
| Changed, new | `git_change_fg`, `git_add_fg` |
| Lines and count | `gutter_fg` |

## Idea or terminal

Any front end keeps the box, the order, the marks and the field that is only there when asked for. Only the terminal forces the two-cell lines and the arrows that stand for folders without a Nerd Font.

## Choices

- Rue picked this box (2026-12-29) over one whose filter field is always there.
- The marks don't come from `git status`, which runs the clean filters a repository configures. Ruvi hashes each file shown with `hash-object --no-filters`. So a file whose line endings Git converts may show `M`.

## Not built yet

A sidebar layout and a preview of the selected file.
