//! What to do when an open buffer's file changes on disk.

use std::path::Path;

/// Decision returned by [`evaluate_external_change`] for a buffer file modified on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChangeDecision {
    /// Automatically reload the clean buffer from disk (`autoread = true`).
    Reload,
    /// Keep current buffer contents and display a non-destructive warning.
    WarnDirty(String),
    /// The file holds what the buffer last read or wrote: there is nothing to do.
    Unchanged,
}

/// Evaluates Ruvi's `autoread` policy when an event is observed for `path`.
/// `unchanged` says that the file still holds what the buffer last read or
/// wrote, as after Ruvi's own save.
#[must_use]
pub fn evaluate_external_change(
    path: &Path,
    buffer_dirty: bool,
    autoread: bool,
    unchanged: bool,
) -> FileChangeDecision {
    if unchanged {
        return FileChangeDecision::Unchanged;
    }
    if buffer_dirty {
        return FileChangeDecision::WarnDirty(format!(
            "WARN: {} changed on disk (buffer has unsaved changes)",
            path.display()
        ));
    }
    if autoread {
        FileChangeDecision::Reload
    } else {
        FileChangeDecision::WarnDirty(format!(
            "WARN: {} changed on disk (autoread disabled)",
            path.display()
        ))
    }
}
