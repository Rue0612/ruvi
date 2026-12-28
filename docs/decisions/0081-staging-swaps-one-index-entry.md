# 0081. Staging swaps one index entry, and only if it is still the one shown

Accepted, 2026-12-28

**Decision:** Ruvi builds the new text of the file in the index itself, stores it with `git hash-object`, and swaps the entry with `git apply --cached` and a patch that names the old and the new object. `git` checks the old one while it holds the lock of the index.
- **What goes in:** the text on screen, saved or not, as gitsigns.nvim does. Lines that are not part of the change stay byte for byte, and new ones take the line breaks the index has.
- **What stays out:** your file. Staging and undoing it change only the index. Resetting is an edit that `u` undoes and that isn't saved.
- **If the index changed** since the signs were drawn, nothing is staged. Undoing a stage also stops if someone staged the file later, or committed.
- **Refused:** files a filter, `ident` or `working-tree-encoding` rewrites, files that are not UTF-8, and any repository where the configuration has a `post-index-change` hook. `core.hooksPath` doesn't turn those off.

- **Limits:** each `git` has those of 0075. One that writes is asked to end before it is killed, also when Ruvi closes, so that it removes the lock of the index.

**Why:** an agent or a terminal can run `git add` at any moment, and staging must not lose that. Nothing a repository configures may run (0040).

**Rejected:**
- `git add -p`, or `git add` on the file: runs its filters, and takes the disk's text, not the one on screen.
- `git update-index --cacheinfo`: replaces whatever is there, also what was staged a moment ago.
- A text patch, as gitsigns.nvim sends: the repository can change how it applies (`apply.whitespace`), and with no context lines it can land in the wrong place.
- Asking before a reset: `u` brings it back.
