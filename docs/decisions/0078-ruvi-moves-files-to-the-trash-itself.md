# 0078. Ruvi moves files to the trash itself

Accepted, 2026-12-28.

**Decision:** `ruvi_core::trash` replaces the `trash` crate. A file is in its place or in the trash, never in neither: Ruvi only renames it, and never copies or deletes. What can't be moved stays, with a message that says why.
- Linux follows the [Freedesktop.org Trash specification](https://specifications.freedesktop.org/trash/1.0), so file managers list and restore what Ruvi moved.
- A file on another disk goes to the trash folder of that disk. If the user can't have one there, it stays, as in GNOME.
- Of a link, the link goes and its target stays.
- The date comes from the `date` program: it has to be in the user's time zone, which Rust's standard library does not know. It has 3 seconds; without a date, the file stays.
- macOS and Windows: not supported yet. The file stays, and a message says so.

**Why:** `trash` 5.4.2 is its last release, and its author plans no more fixes, not even for security. The rename has no moment in which the file could be lost.

**Rejected:**
- `trash2`, which calls itself the successor: new, with one maintainer and few users.
- `gio trash` or another program: not every system has one.
- Copying to the home trash and deleting the original when the disk has no trash: a failure in the middle can lose part of a folder.
- Windows' usual calls (`IFileOperation`, `SHFileOperation`, PowerShell): they can delete for good a file on a network share, or one too large for the Recycle Bin. The one that never does, `ITransferSource::RecycleItem`, needs `unsafe` code.

**To come back to:** macOS can use Apple's own call, `NSFileManager.trashItemAtURL`, which `objc2-foundation` offers without `unsafe`. Windows needs a safe way to `RecycleItem`.
