# 0046. A write asks before replacing a file that changed on disk

Accepted, 2026-12-26

**Decision:** each buffer remembers the length and SHA-256 of the bytes last read or written. A write that would replace other bytes stops and asks, in the standard dialog, whether to overwrite. The default, and `<Esc>`, is to cancel. `:w!` does not ask.
- **As Neovim:** the question, `:w!`, and writing a deleted file without one.
- **What counts:** the bytes, not the date or the inode, as for reviews (0039). A file written again with the same text is no change.
- **Yes** covers only what was on disk when the question was asked. A later change is asked about again.
- **Several files:** `:wa` saves the unchanged ones, then asks about each of the others. It can skip one and go on, or cancel the rest.
- **Not covered:** a write that lands between the check and the rename, and `:w <other file>` over an existing file.

**Why:** an agent, Git or another editor writes files Ruvi has open, and a silent `:w` loses that work.

**Rejected:**
- Refuse with an error, as for a review: saving your own buffer is a common, deliberate act, and Neovim asks.
- Compare dates, as Neovim does: it asks about files that did not change.
- Offer a diff or a merge in the question: more than Neovim does, and `:e!` already takes the disk's version.
