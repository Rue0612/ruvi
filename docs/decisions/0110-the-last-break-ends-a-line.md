# 0110. The last line break ends a line

Accepted, 2026-12-29

**Decision:** the line break at the end of a file ends its last line and doesn't start another, as in Vim. `a\nb\n` has two lines.
- The buffer still holds every byte of the file. Saving, Git, language servers, reviews and plugins see the text as it is on disk.
- `ruvi_core::file_lines` is the one place that says how many lines a text has and where the last one ends. The cursor never goes past that end.
- An edit by the user is an edit of lines (`commit_active`): it doesn't take the last break away, and a new empty last line gets a break of its own. Any other edit changes exactly the bytes it is given (`commit_buffer`).

**Why:** Ruvi showed one empty line more than Neovim in almost every file. `G`, `p` at the end and the line count were all off by one.

**Limits:**
- A file without a last break gets one when a new empty line ends it, even if text is then typed there. Only that break can say that the empty line exists.
- Positions from language servers and plugins may still name the place after the last break.

**Rejected:**
- Holding the text without its last break, and a mark that the file had one: about 20 places that save, compare or send the text would have to put it back. A mistake there would damage files.
- Hiding the line only when drawing: the cursor could still go there.
