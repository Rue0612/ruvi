//! Lazy, long-lived OS clipboard backend backed by `arboard`.
//!
//! Constructing [`OsClipboard`] performs **zero** X11/Wayland/D-Bus initialization;
//! `arboard::Clipboard::new()` is deferred until the first `get_text` or `set_text`
//! call after Frame 1 has already rendered.

use std::sync::Mutex;

use ruvi_core::editor::{Clipboard, ClipboardError};

#[derive(Default)]
struct LazyClipboardInner {
    handle: Option<arboard::Clipboard>,
    attempted: bool,
}

/// Long-lived OS clipboard handle implementing [`ruvi_core::editor::Clipboard`].
///
/// Initialization of `arboard::Clipboard` is strictly lazy so cold startup avoids
/// window-system connection overhead before Frame 1.
#[derive(Default)]
pub struct OsClipboard {
    // Mutex provides `Sync` safely without `unsafe` while `&mut self` methods use `get_mut()`.
    inner: Mutex<LazyClipboardInner>,
}

impl std::fmt::Debug for OsClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let connected = self
            .inner
            .lock()
            .map(|guard| guard.handle.is_some())
            .unwrap_or(false);
        f.debug_struct("OsClipboard")
            .field("connected", &connected)
            .finish()
    }
}

impl OsClipboard {
    /// Creates a new uninitialized [`OsClipboard`] with zero OS/display overhead.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `arboard::Clipboard::new()` has already been attempted.
    #[must_use]
    pub fn has_attempted_init(&self) -> bool {
        self.inner.lock().map(|g| g.attempted).unwrap_or(false)
    }

    /// Returns `true` if the underlying `arboard::Clipboard` handle is currently active.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.handle.is_some())
            .unwrap_or(false)
    }

    fn ensure_handle(&mut self) -> Result<&mut arboard::Clipboard, ClipboardError> {
        let inner = self
            .inner
            .get_mut()
            .map_err(|e| ClipboardError::Failed(e.to_string()))?;

        if inner.handle.is_none() {
            inner.attempted = true;
            let cb = arboard::Clipboard::new()
                .map_err(|e| ClipboardError::Unavailable(e.to_string()))?;
            inner.handle = Some(cb);
        }

        inner
            .handle
            .as_mut()
            .ok_or_else(|| ClipboardError::Unavailable("clipboard handle missing".to_owned()))
    }
}

impl Clipboard for OsClipboard {
    fn get_text(&mut self) -> Result<String, ClipboardError> {
        let cb = self.ensure_handle()?;
        cb.get_text()
            .map_err(|e| ClipboardError::Failed(e.to_string()))
    }

    fn set_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        let cb = self.ensure_handle()?;
        cb.set_text(text.to_owned())
            .map_err(|e| ClipboardError::Failed(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_clipboard_defers_arboard_init_until_first_use() {
        let mut cb = OsClipboard::new();
        assert!(!cb.has_attempted_init());
        assert!(!cb.is_connected());

        // Calling get_text triggers lazy initialization; in headless CI it returns
        // ClipboardError::Unavailable without panicking, and marks init attempted.
        let _ = cb.get_text();
        assert!(cb.has_attempted_init());
    }
}
