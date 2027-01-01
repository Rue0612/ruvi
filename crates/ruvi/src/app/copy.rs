//! Copies what the user chose to copy: a text in a plugin's window (decision
//! 0102), or the address of a page.

use ruvi_core::editor::Clipboard;

use crate::clipboard::OsClipboard;

/// How much of the copied text the message shows, in characters. Short, so the
/// message fits on its line.
const SHOWN_CHARS: usize = 30;

/// Puts text in the system's clipboard. It stays alive with Ruvi: on X11 and
/// Wayland the text is gone when the program that copied it lets go.
pub(crate) struct Copier {
    system: Box<dyn Clipboard>,
    /// What the terminal should copy instead.
    for_terminal: Option<String>,
}

impl Default for Copier {
    fn default() -> Self {
        Self::new(Box::new(OsClipboard::new()))
    }
}

impl Copier {
    pub(crate) fn new(system: Box<dyn Clipboard>) -> Self {
        Self {
            system,
            for_terminal: None,
        }
    }

    /// Copies `text` and returns what to tell the user. Without a clipboard to
    /// reach, as over SSH, it leaves the text for the terminal.
    pub(crate) fn copy(&mut self, text: String) -> String {
        let chars = text.chars().count();
        if let Err(err) = self.system.set_text(&text) {
            log::warn!("the system's clipboard refused a copy: {err}");
            self.for_terminal = Some(text);
            return format!("No system clipboard: asked the terminal to copy {chars} characters");
        }
        let start: String = text.chars().take(SHOWN_CHARS).collect();
        let more = if chars > SHOWN_CHARS { "…" } else { "" };
        format!("Copied {chars} characters: {start}{more}")
    }

    /// The text to send to the terminal, once.
    pub(crate) fn take_for_terminal(&mut self) -> Option<String> {
        self.for_terminal.take()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ruvi_core::editor::{ClipboardError, MemoryClipboard};

    use super::*;

    pub(crate) struct NoClipboard;

    impl Clipboard for NoClipboard {
        fn get_text(&mut self) -> Result<String, ClipboardError> {
            Err(ClipboardError::Unavailable("none".to_owned()))
        }

        fn set_text(&mut self, _text: &str) -> Result<(), ClipboardError> {
            Err(ClipboardError::Unavailable("none".to_owned()))
        }
    }

    #[test]
    fn a_copy_says_how_much_and_shows_its_start() {
        let mut copier = Copier::new(Box::new(MemoryClipboard::new()));
        let address = format!("https://example.com/{}", "a".repeat(80));
        assert_eq!(
            copier.copy(address.clone()),
            "Copied 100 characters: https://example.com/aaaaaaaaaa…"
        );
        assert_eq!(copier.system.get_text().unwrap(), address);
        assert_eq!(copier.take_for_terminal(), None);
    }

    #[test]
    fn without_a_clipboard_the_terminal_gets_it_once() {
        let mut copier = Copier::new(Box::new(NoClipboard));
        let said = copier.copy("https://example.com".to_owned());
        assert!(said.starts_with("No system clipboard"), "{said}");
        let left = copier.take_for_terminal();
        assert_eq!(left.as_deref(), Some("https://example.com"));
        assert_eq!(copier.take_for_terminal(), None);
    }
}
