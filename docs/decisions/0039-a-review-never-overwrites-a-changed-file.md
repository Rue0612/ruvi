# 0039. A review never overwrites a file that changed on disk

Accepted, 2026-12-24. Open files: 0063.

**Decision:** `review/propose` remembers what each unopened file held. `<leader>hf` checks every file with accepted changes against that first. If one was changed, deleted, created or put behind a link, nothing is applied, the message names it, and the review stays open. Rejecting that file applies the rest.
- **Unopened:** a buffer no window has shown and with no unsaved change doesn't make a file open. A finished review leaves one, and the next review of that file is saved too.
- **What counts:** the bytes, not the date. A file written again with the same text is no change.
- **Links:** a review never writes through a link that was not there when it opened, whatever the link leads to.
- **While saving:** each file is checked again right before the new one takes its place, and a new file never replaces one. If a file fails then, the ones before it stay saved and the review stays open for the rest.
- **Not covered:** for an existing file, no portable call compares and replaces in one step. A write that lands between the last check and the rename is lost.

**Why:** a proposal is a whole new text for a file, so saving it over another version drops that version. Refusing is the only answer that never loses work.

**Rejected:**
- Ask whether to overwrite: one wrong key loses the work, and the question can't show what would be lost.
- Merge both versions: the result is text nobody reviewed.
- Apply the other files and skip this one: half a change can break the build without anyone choosing it.
- Compare dates or inodes: they miss some changes and see others where there are none.
