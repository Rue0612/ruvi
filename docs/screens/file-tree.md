# File tree

The files of the project, to open, create, rename and remove them. Pictures: the `catppuccin-mocha` theme, 100×28 cells.

## What it is for

To find a file by where it is, and to change the folders without leaving Ruvi. `:help file-tree` lists every key.

## States

### 1. Browsing

A box over the dimmed editor, titled with the folder's name. Folders come first. A line runs down from each open folder to its entries. A file that differs from the last commit has a mark at the right and its name the same color. A file with errors or warnings has a `•` before that mark, and a closed folder the worst one of what is in it.

![The tree in its box](https://raw.githubusercontent.com/Rue0612/ruvi-media/08c702f3ec64ddce4fa6de3143aad86667460de9/ruvi/file-tree-problems/open-folder.png)

### 2. Filtering

The field appears after `/` and is gone once it is cleared. It says how many entries were found, out of the project's files. The found letters are colored. It also finds what is in closed folders and shows them open; ignored files are found only in open ones.

![Filtering](https://raw.githubusercontent.com/Rue0612/ruvi-media/9d68cebd60eaa7776ec5c339ecfffddea29b210f/ruvi/file-tree-box-3/filter.png)

### 3. Writing a name

`a` and `r` write under the entries, and the keys at the foot change with what is being done.

![Creating a file](https://raw.githubusercontent.com/Rue0612/ruvi-media/a3443a08bc9164e4bb8ca35748a69671a5dcf397/ruvi/file-tree-box-2/new.png)

After a rename, the message line says what the language server changed in other files. They have tabs, and nothing is saved.

![After a rename](https://raw.githubusercontent.com/Rue0612/ruvi-media/5bb48ff2eef61c7fc3b92a884deec2b3959f29c2/ruvi/file-tree-rename/renamed.png)

### 4. Moving to the trash

![Asking before the trash](https://raw.githubusercontent.com/Rue0612/ruvi-media/a3443a08bc9164e4bb8ca35748a69671a5dcf397/ruvi/file-tree-box-2/trash.png)

### 5. In the sidebar

With `file_tree_layout = "sidebar"` the tree is at the left, over the whole height, and nothing is dimmed. It stays while files are edited. Its keys show at the foot only while it has them, and then the cursor is in it, on the first letter of the selected name.

![The sidebar](https://raw.githubusercontent.com/Rue0612/ruvi-media/08c702f3ec64ddce4fa6de3143aad86667460de9/ruvi/file-tree-problems/sidebar.png)

![Filtering in the sidebar](https://raw.githubusercontent.com/Rue0612/ruvi-media/f7ff8ef946763f98a1ccb8f300923161007ac28d/ruvi/file-tree-sidebar/filter.png)

After a file is opened, the code has the keys:

![Code beside the sidebar](https://raw.githubusercontent.com/Rue0612/ruvi-media/f7ff8ef946763f98a1ccb8f300923161007ac28d/ruvi/file-tree-sidebar/code.png)

### 6. With the file beside the list

With `file_tree_layout = "preview"` the box takes most of the screen and stays as tall whatever the list holds. The text of the selected file is at the right, with its line numbers and colors; a folder leaves it empty. The wheel over the text scrolls it. On a screen under 90 columns or 16 rows it is the plain box.

![The tree with the preview](https://raw.githubusercontent.com/Rue0612/ruvi-media/3754994b4193f8f3c751a0c507b945a53d59b50c/ruvi/file-tree-preview/preview.png)

![Filtering with the preview](https://raw.githubusercontent.com/Rue0612/ruvi-media/3754994b4193f8f3c751a0c507b945a53d59b50c/ruvi/file-tree-preview/filter.png)

## Actions

| `config.toml` name | Key | What it does |
| --- | --- | --- |
| `file_tree.toggle` | `\` | Open or close |
| `file_tree.activate` | `<CR>` | Open the file or folder |
| `file_tree.create` / `rename` / `delete` | `a` / `r` / `d` | New, rename, move to the trash |
| `file_tree.filter` | `/` | Filter |
| `file_tree.menu` | `m` | Open the entry's [menu](context-menu.md) |
| `file_tree.leave` | `<C-Right>`, `<C-w>l` | From the sidebar to the code |
| `file_tree.command_line` | `:` | Open the command line: the box closes, the sidebar stays |
| `file_tree.close` | `q` | Close |

A click opens an entry, a right click opens its menu, and a click beside the box closes it. Beside the sidebar, a click moves the keys to the code; the wheel scrolls what is under the pointer, and dragging the sidebar's last column changes its width.

## Colors

| What | Theme key |
| --- | --- |
| Box and its bar | the shared box (decision 0099) |
| Selected row | `dialog_selected_bg`, `dialog_selected_fg` if the theme sets it ([decision 0128](../decisions/0128-the-selected-row-can-be-a-full-block.md)) |
| Filter field and the text beside the list | `float_bg` |
| Folder names | `float_title_fg` |
| Folder icons | `folder` in `[file_icons]`, or else `statusline_mode_bg` |
| File icons | the `[file_icons]` table |
| Errors, warnings | `diagnostic_error_fg`, `diagnostic_warn_fg` |
| Changed, new | `git_change_fg`, `git_add_fg` |
| Lines and count | `gutter_fg` |

## Idea or terminal

Any front end keeps the box, the order, the marks and the field that is only there when asked for. Only the terminal forces the two-cell lines and the arrows that stand for folders without a Nerd Font.

## Choices

- Rue picked this box (2026-12-29) over one whose filter field is always there.
- The marks don't come from `git status`, which runs the clean filters a repository configures. Ruvi hashes each file shown with `hash-object --no-filters`. So a file whose line endings Git converts may show `M`.

- The mark of errors is the one beside the code, in a column of its own, so that the Git marks stay in line. It doesn't color the name, which says what Git knows.
- It is there for files that are not open too, as their language server tells it. Infos and hints are left out: some servers have one in almost every file.

- Rue picked the sidebar as an option beside the box, which is the default.
- `<C-Left>` and `<C-w>h` enter the sidebar as if it were a window, and `<Esc>` leaves it without closing it.
- It starts 35 columns wide, never takes more than half the screen, and under 60 columns the box shows instead.
- It is not drawn beside a plugin's view, such as a chat. The debugger's panel takes its place while it is open, and the tree then opens in the box.
- The preview is the one of the searches: the same shape of box, the same reading and limits (decision 0103).
- A rename waits for the language servers before it touches the disk, since they answer about the files as they are. There is no question after the name: the edits wait unsaved, as those of `grn`.
- It reads the folders again when a file is saved, when Git or an open file changes, and when the terminal gets the focus back. Any other change made outside Ruvi shows after `R`.
