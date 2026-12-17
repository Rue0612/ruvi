//! Formatting through the language servers: `<leader>f` and format on save.
//!
//! Both ask the servers for the edits of the whole file and apply them as one
//! undo step ([`refactor::apply_plan`](super::refactor::apply_plan)). Format
//! on save runs just before a write and waits for the server a bounded time
//! ([`FormatConfig::timeout_ms`]); when the server is slow or fails, the
//! file is written as it is.

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_protocols::lsp::format::FormatSettings;
use ruvi_protocols::lsp::refactor::RefactorOp;

use super::sync::LspSync;
use super::sync_actions::RefactorKind;
use crate::config::FormatConfig;

/// The key command that formats the buffer.
pub const FORMAT_COMMAND: &str = "lsp.format";

/// How long `<leader>f` waits for a server, in seconds (it does not block).
const FORMAT_KEY_TIMEOUT: Duration = Duration::from_secs(5);

/// How often the main thread looks for the server's answer while a write waits.
const SAVE_POLL_INTERVAL: Duration = Duration::from_millis(1);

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

    /// Formats the active buffer right before it is written, waiting at most
    /// `config.timeout_ms` for the server. Returns a message to show when the
    /// buffer was formatted or the server failed; `None` when no server
    /// formats this file or nothing changed.
    pub fn format_before_write(
        &mut self,
        editor: &mut EditorState,
        config: &FormatConfig,
    ) -> Option<String> {
        let timeout = Duration::from_millis(config.timeout_ms);
        let op = RefactorOp::Format(settings(editor, timeout));
        // No server attached: the question is not even sent.
        if self
            .ask_refactor(editor, 0, RefactorKind::Format { save: true }, op)
            .is_some()
        {
            return None;
        }
        let deadline = Instant::now() + timeout;
        while self.pending_refactor.is_some() && Instant::now() < deadline {
            self.sync(editor, false);
            std::thread::sleep(SAVE_POLL_INTERVAL);
        }
        if self.pending_refactor.take().is_some() {
            return Some("Format timed out; written as it was".to_owned());
        }
        self.take_message()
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
