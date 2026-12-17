//! What to do when an open buffer's file changes on disk.

use std::path::Path;

/// Decision returned by [`evaluate_external_change`] for a buffer file modified on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChangeDecision {
    /// Automatically reload the clean buffer from disk (`autoread = true`).
    Reload,
    /// Keep current buffer contents and display a non-destructive warning.
    WarnDirty(String),
    /// Ignore the event because it falls within a self-save suppression window.
    IgnoreSelfSave,
}

/// Evaluates Ruvi's `autoread` policy when an external modification is observed for `path`.
#[must_use]
pub fn evaluate_external_change(
    path: &Path,
    buffer_dirty: bool,
    autoread: bool,
    suppressed: bool,
) -> FileChangeDecision {
    if suppressed {
        return FileChangeDecision::IgnoreSelfSave;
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
