//! Formatting through the language servers: `<leader>f` and format on save.
//!
//! Both ask the servers for the edits of the whole file and apply them as one
//! undo step ([`refactor::apply_plan`](super::refactor::apply_plan)). Format
//! on save starts asynchronously before a write and waits on the main event
//! loop for at most [`FormatConfig::timeout_ms`]; when the server is slow or
//! fails, the file is written as it is.

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_protocols::lsp::format::FormatSettings;
use ruvi_protocols::lsp::refactor::RefactorOp;

use super::sync::LspSync;
use super::sync_actions::RefactorKind;
use crate::config::FormatConfig;

/// The key command that formats the buffer.
pub const FORMAT_COMMAND: &str = "lsp.format";

/// Status message shown when format-on-save exceeds `FormatConfig::timeout_ms`.
pub const FORMAT_TIMEOUT_MESSAGE: &str = "Format timed out; written as it was";

/// How long `<leader>f` waits for a server, in seconds (it does not block).
const FORMAT_KEY_TIMEOUT: Duration = Duration::from_secs(5);

/// How much longer than the save the server's request lasts, so the save's own
/// limit is always the one that ends it and says so.
const SAVE_REQUEST_GRACE: Duration = Duration::from_secs(1);

/// In-flight format-on-save request tracked by the main event loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingFormat {
    /// The [`LspSync`] refactor request identifier.
    pub id: u64,
    /// When the editor stops waiting and writes the buffer as it is.
    pub deadline: Instant,
}

/// Whether a buffer of `filetype` is formatted before it is written.
#[must_use]
pub fn formats_on_save(config: &FormatConfig, filetype: Option<&str>) -> bool {
    config.on_save && !filetype.is_some_and(|ft| config.skip_filetypes.iter().any(|s| s == ft))
}

fn settings(editor: &EditorState, timeout: Duration) -> FormatSettings {
    let options = editor.active_buffer().options();
    FormatSettings {
        tab_size: u32::from(options.shiftwidth),
        insert_spaces: options.expandtab,
        timeout,
    }
}

impl LspSync {
    /// Formats the active buffer (`<leader>f`). The edits are applied when
    /// the server answers; a message to show right away is returned.
    pub fn format(&mut self, editor: &EditorState) -> Option<String> {
        let op = RefactorOp::Format(settings(editor, FORMAT_KEY_TIMEOUT));
        self.ask_refactor(editor, 0, RefactorKind::Format { save: false }, op)
    }

    /// Starts formatting the active buffer before a write without blocking the
    /// main thread. Returns the pending refactor ID and deadline when a server
    /// is attached; `None` when no server tracks this buffer.
    pub fn start_format_before_write(
        &mut self,
        editor: &EditorState,
        config: &FormatConfig,
    ) -> Option<PendingFormat> {
        let timeout = Duration::from_millis(config.timeout_ms);
        let op = RefactorOp::Format(settings(editor, timeout + SAVE_REQUEST_GRACE));
        // No server attached: the question is not even sent.
        if self
            .ask_refactor(editor, 0, RefactorKind::Format { save: true }, op)
            .is_some()
        {
            return None;
        }
        Some(PendingFormat {
            id: self.next_refactor_id,
            deadline: Instant::now() + timeout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_and_cpp_are_skipped_on_save_and_the_rest_is_formatted() {
        // Why: Rue's conform setup leaves C and C++ alone (their formatter
        // fights the project's style), everything else is formatted.
        let config = FormatConfig::default();
        assert!(formats_on_save(&config, Some("rust")));
        assert!(formats_on_save(&config, None));
        assert!(!formats_on_save(&config, Some("c")));
        assert!(!formats_on_save(&config, Some("cpp")));
    }

    #[test]
    fn turning_it_off_skips_every_filetype() {
        let config = FormatConfig {
            on_save: false,
            ..FormatConfig::default()
        };
        assert!(!formats_on_save(&config, Some("rust")));
    }

    #[test]
    fn the_skip_list_comes_from_the_config() {
        let config: FormatConfig = toml::from_str("skip_filetypes = [\"lua\"]").unwrap();
        assert!(!formats_on_save(&config, Some("lua")));
        assert!(
            formats_on_save(&config, Some("c")),
            "the list replaces the default"
        );
        assert_eq!(config.timeout_ms, 500);
    }
}
