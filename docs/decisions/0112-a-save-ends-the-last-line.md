# 0112. A save ends the last line

Accepted, 2026-12-29

**Decision:** when the user saves a file whose last line has no line break, Ruvi adds it, as Vim does (`fixendofline = true` in `config.toml`).
- `insert_final_newline` in `.editorconfig` wins over the option, on or off.
- An empty file stays empty. A file that Ruvi doesn't read whole as text is never changed.
- After the save the buffer holds the break too, so the text on screen and the file are the same.
- Only the user's saves do this. A review compares and writes the exact text that was accepted ([0039](0039-a-review-never-overwrites-a-changed-file.md)).

**Why:** most tools expect the break, and Neovim adds it. Rue chose the same.

**Limits:**
- The break joins the last undo step. Otherwise the first `u` after a save would seem to do nothing.
- While there is something to redo, a save adds no break: the redo would then add an empty line.

**Rejected:**
- Adding it only to the file: the buffer would differ from the disk, and Git signs, language servers and reviews would see a change.
- Adding it at the first edit: a file would change its end before the user saves.
