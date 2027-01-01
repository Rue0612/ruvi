# 0157. Ruvi can save by itself

Accepted, 2027-01-01

**Decision:** `auto_save = true` saves every file with unsaved changes once no key was pressed for `auto_save_delay` (1000 ms). It is off by default.
- **When:** only in Normal mode, with no command half typed, no question open and no program running. Nothing wakes Ruvi when there is nothing to save.
- **Only what is sure:** it writes over a file that still holds what Ruvi last read or wrote there (0046). Where `:w` would ask or refuse, it leaves the file, and it never opens or answers a question.
- **Stricter than `:w`,** because nobody asked for this save. It also leaves:
  - a file that was deleted or never saved, which `:w` makes;
  - a file marked read-only on disk, which `:w` replaces;
  - changes that are not the user's: a plugin with `editor-write` may not write files, so its text must not reach the disk alone. The same goes for a recovery copy, and for an undo that goes back past a text read from the disk (0134);
  - a file outside the current folder, or inside `.git`. `git commit`, `crontab -e` and the like take a saved file as a yes;
  - `config.toml`, because a save applies it at once, `sites` included (0057).
- **What it writes** is what `:w` writes (0112, 0133), except that the line the user is on keeps its blanks, and nothing is formatted.
- **Said once:** a message names the file and the reason. Each text is tried once.

**Why:** the edit is safe on disk without a thought, and language servers and agents see it. A save the user didn't ask for must never be the one that loses something.

**Limits:**
- As for `:w`, a write that lands between the check and the rename is lost.
- A rename through a language server counts as the user's, so its files are saved too.

**Rejected:**
- Saving when a file or the window loses the focus: the pause already covers both, with one rule to remember.
- Saving while typing in Insert mode: half a word would reach the disk, and recovery copies (0043) already keep it.
- Formatting too: the text would move under the cursor at every pause.
