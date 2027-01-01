//! Theme-name completion for `:colorscheme` and `:colo`.

use ruvi_modal::CompletionResult;

use super::ExCompleter;
use crate::theme::discover_themes;

impl ExCompleter {
    /// Completes built-in and custom theme names after `:colorscheme` / `:colo`,
    /// including after an optional `--save` flag.
    pub(super) fn themes(
        &self,
        arg: &str,
        start: usize,
        max_items: usize,
    ) -> Option<CompletionResult> {
        let (word, word_start) = if let Some(after_save) = arg.strip_prefix("--save") {
            let trimmed = after_save.trim_start();
            if trimmed.len() == after_save.len() {
                // Still typing `--save` without a trailing space.
                return None;
            }
            let offset = arg.len() - trimmed.len();
            (trimmed, start + offset)
        } else {
            (arg, start)
        };
        if word.contains(char::is_whitespace) {
            return None;
        }
        let entries = discover_themes(self.themes_dir.as_deref())
            .into_iter()
            .map(|entry| {
                (
                    entry.name,
                    String::new(),
                    entry.description.to_owned(),
                    Vec::new(),
                )
            });
        let items = self.rank(word, entries, max_items);
        (!items.is_empty()).then_some(CompletionResult {
            start: word_start,
            items,
        })
    }
}
