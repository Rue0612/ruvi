# 0048. Every open file is a tab, with one preview tab

Accepted, 2026-12-26. The look of the tabs is now in [0127](./0127-one-mark-per-tab.md).

**Decision:** as in VS Code, an open file always has a tab, and no file stays open out of sight. It is open while a window shows it.
- Opening a file that is already open goes to its tab.
- Closing the tab closes the file, and asks first if there are unsaved changes.
- `:bn` and `:bp` walk the tabs.
- A file you only look at uses the one preview tab, which the next such file takes over. Editing or pinning it makes it a normal tab.
- The screen is not divided by default (0004). `:split file` goes to the file's tab, and `:split` alone only says that the file is already open. `:diffsplit` still splits, and so does everything when `[windows]` asks for it.
- A tab shows only the file name. Files with the same name also show the folders that tell them apart.
- Tabs that don't fit are split into pages. The bar shows the current tab's page and counts the hidden tabs at each end.
- Nothing sits in the last column. Neovim puts an `X` there to close the current tab; on this bar it looked loose, and each tab already has its own close icon.

The tabline already shows from the second tab on (`showtabline = 1`), so it stays as it is.

This extends 0004, which opens new windows in tabs, to files. It departs from Neovim's hidden buffers on purpose.

How a file closes:
- The core refuses to close a window when that would lose unsaved changes, so no command, click or plugin can. Only the user's own answer, or a `!`, drops them.
- The question is a dialog: save, close without saving, cancel. Closing without saving has no letter, so a key typed too early can't lose work. A file without a name is not offered saving.
- `:only` has no single file to ask about, so it stops.
- The jump list goes along to the next tab, so `<C-o>` still goes back.

The preview tab:
- A file is the preview from the moment it gets a tab until it is edited. A file that was edited stays, also after an undo.
- Splitting it keeps it, and so does pinning: `<leader>k` (`tab.pin`), `:pin` or a double click on the tab.
- Files named on the command line or with `:tabnew` are not previews.
- The preview closes like any tab, so its local marks go with it. It had no changes to lose.

- When a file enters it, the tab types the word `preview` next to its dotted mark, holds it for `tab_preview_hold` and erases it. The word and the mark are gray. Any key skips it, the mouse over the tab brings the word back, and with `tab_preview_animation` off the word stays.
- Only a letter due wakes the editor, so it is idle once the word is gone. The core keeps how much of the word shows, so every frontend draws the same.
- Tabs that don't fit are paged as if the whole word were there, so none moves to another page while it is typed. A row too narrow drops the word, not the name.

Files opened in the background:
- One with unsaved changes gets a tab at the end of the bar, and the user stays where they are. A language server's rename does this.
- One with none, such as a file a review already saved, has no tab and is not listed. Ruvi keeps its text only so that undo still works.
- A file opened from a plugin's tab, inside that tab's folder, keeps that folder as its root.

**Why:** what is open is what you see in the tabs, and looking around does not pile tabs up.

**Rejected:**
- Hidden buffers, as in Neovim: files stay open with nothing on screen to show it.
- A tab for every file, with no preview tab: tabs pile up while you only look around.

**Open:**
- What makes a file old, for the option in `T3.7` that closes old files. Saving automatically is in [0157](./0157-ruvi-can-save-by-itself.md).
