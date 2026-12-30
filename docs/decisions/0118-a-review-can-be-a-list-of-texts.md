# 0118. A review can be a list of texts

Accepted, 2026-12-30 (Rue). Adds to [0031](./0031-review-code-and-map-views.md).

**Decision:** `review/propose` takes an optional `list`, what one text is called (`"note"`). The changes are then texts to keep or leave out, and not code.
- **Plain text:** one window, no green and no `+`, edited with Vim's keys as any proposal. There is no other view.
- **The headings are real lines** of the file, and each hunk is the text under one. Ruvi draws a heading as a rule that ends in `✓ kept`, `✗ left out` or `not kept yet`, and makes the first line of the text bold.
- **The keys are the review's,** shown at the bottom with what they do now.
- **Leaving a text out asks for no reason,** since no agent works on it again. `rejectionReasons` still names it, with an empty reason, so that the plugin can tell a no from no answer.
- **A changed or deleted heading** joins the text under it, which waits for an answer again.
- **The file isn't left open** when the review finishes, unless the user had it open: it is the plugin's own.
- **The files are the plugin's own,** in its data directory and named by path. A change to any other file is shown with its diff. A list is refused, also when it finishes, while one of its files is open by another name of the same file on disk.

**Why:** the harness's agents write notes that the user reads, corrects and keeps. Rue wanted them to open as text, to edit by hand, "like the review mode". The review already has the editing, the answers and the finish.

**Rejected:**
- A card and a window with the notes: they can't be edited there, and Rue found them ugly.
- The review as it is: a note all in green, with a `+` on each line, reads as code.
- Headings that are drawn and aren't in the text: Ruvi would have to follow where each text starts through every edit and undo. A diff can't tell two texts apart when nothing stands between them.
- Another call and another screen: the same keys would have to be built, and learned, twice.
