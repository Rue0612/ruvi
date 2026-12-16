//! Live completion popup for the Ex command line (`:`).
//!
//! The engine owns the popup state (items, selection, scroll) and applies a
//! selected item to the line. *What* can be completed is decided by a
//! [`CmdlineCompleter`] the host installs, so the engine knows nothing about
//! help tags, files or packages.

use ruvi_core::editor::{CmdlineCompletionSnapshot, EditorState};

use super::*;

/// One completion candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionItem {
    /// Text that replaces the word being completed.
    pub text: String,
    /// Text shown in the popup (defaults to `text` when empty).
    pub label: String,
    /// Short description shown next to the label.
    pub detail: String,
}

/// The candidates for the word under the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionResult {
    /// Byte offset in the line where the completed word starts.
    pub start: usize,
    /// Candidates, best first.
    pub items: Vec<CompletionItem>,
}

/// What a [`CmdlineCompleter`] can look at besides the typed line.
#[derive(Clone, Copy)]
pub struct CompletionContext<'a> {
    /// The editor, for buffers, options and the working directory.
    pub editor: &'a EditorState,
    /// Ex commands added at run time (plugins), completed like built-ins.
    pub user_commands: &'a UserCommands,
    /// Most candidates to return.
    pub max_items: usize,
}

/// Source of Ex command-line completions, installed by the host.
pub trait CmdlineCompleter: Send + Sync {
    /// Candidates for the word that ends at the end of `line_before_cursor`
    /// (the line without its leading `:`), or `None` when nothing applies.
    fn complete(
        &self,
        line_before_cursor: &str,
        cx: &CompletionContext<'_>,
    ) -> Option<CompletionResult>;
}

/// User settings for the popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmdlineCompletionSettings {
    /// Master switch (`[cmdline_completion] enabled`).
    pub enabled: bool,
    /// Most candidates computed and listed.
    pub max_items: usize,
    /// Rows of the popup shown at once.
    pub visible_rows: usize,
    /// Characters typed before the popup opens.
    pub min_chars: usize,
}

impl Default for CmdlineCompletionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 200,
            visible_rows: 10,
            min_chars: 0,
        }
    }
}

/// Live popup state.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompletionState {
    start: usize,
    items: Vec<CompletionItem>,
    selected: Option<usize>,
    scroll: usize,
    /// Line (before the cursor) the candidates were computed for.
    typed: String,
}

impl ModalEngine {
    /// Installs the completion source and settings (`[cmdline_completion]`).
    pub fn set_cmdline_completion(
        &mut self,
        completer: Option<Arc<dyn CmdlineCompleter>>,
        settings: CmdlineCompletionSettings,
    ) {
        self.completer = completer;
        self.completion_settings = settings;
        self.completion = None;
    }

    /// Recomputes the popup for the current line. Called after every edit.
    pub(crate) fn refresh_completion(&mut self, editor: &EditorState) {
        self.completion = None;
        if !self.completion_settings.enabled || self.cmdline_kind != CmdlineKind::Ex {
            return;
        }
        let Some(completer) = self.completer.as_ref() else {
            return;
        };
        let cursor = self.cmdline_cursor.min(self.cmdline.len());
        let typed = &self.cmdline[..cursor];
        if typed.chars().count() < self.completion_settings.min_chars {
            return;
        }
        let cx = CompletionContext {
            editor,
            user_commands: &self.user_commands,
            max_items: self.completion_settings.max_items,
        };
        let Some(result) = completer.complete(typed, &cx) else {
            return;
        };
        if result.items.is_empty() {
            return;
        }
        self.completion = Some(CompletionState {
            start: result.start.min(cursor),
            items: result.items,
            selected: None,
            scroll: 0,
            typed: typed.to_owned(),
        });
    }

    /// Moves the selection (`Tab` / `S-Tab` / `C-n` / `C-p`) and puts the
    /// selected item in the line. Returns `false` when no popup is open.
    pub(crate) fn cycle_completion(&mut self, next: bool, editor: &mut EditorState) -> bool {
        if self.mode != Mode::Command {
            return false;
        }
        let rows = self.completion_settings.visible_rows.max(1);
        let Some(state) = self.completion.as_mut() else {
            return false;
        };
        let cursor = self.cmdline_cursor.min(self.cmdline.len());
        let len = state.items.len();
        state.selected = match (state.selected, next) {
            (None, true) => Some(0),
            (None, false) => Some(len - 1),
            (Some(i), true) => (i + 1 < len).then_some(i + 1),
            (Some(i), false) => i.checked_sub(1),
        };
        match state.selected {
            Some(i) if i < state.scroll => state.scroll = i,
            Some(i) if i >= state.scroll + rows => state.scroll = i + 1 - rows,
            None => state.scroll = 0,
            Some(_) => {}
        }
        let word = match state.selected {
            Some(i) => state.items[i].text.clone(),
            None => state.typed[state.start..].to_owned(),
        };
        let tail = self.cmdline[cursor..].to_owned();
        self.cmdline.truncate(state.start);
        self.cmdline.push_str(&word);
        self.cmdline_cursor = self.cmdline.len();
        self.cmdline.push_str(&tail);
        // Only the preview follows: the candidates stay as they were.
        self.on_cmdline_changed(editor);
        true
    }

    /// Closes the popup until the next edit (`C-e`). Returns `false` when it
    /// was not open.
    pub(crate) fn dismiss_completion(&mut self) -> bool {
        self.mode == Mode::Command && self.completion.take().is_some()
    }

    /// The popup for rendering.
    pub(crate) fn completion_snapshot(&self) -> Option<CmdlineCompletionSnapshot> {
        let state = self.completion.as_ref()?;
        let rows = self.completion_settings.visible_rows.max(1);
        let end = (state.scroll + rows).min(state.items.len());
        Some(CmdlineCompletionSnapshot {
            start_byte: state.start,
            items: state.items[state.scroll..end]
                .iter()
                .map(|i| {
                    let label = if i.label.is_empty() {
                        &i.text
                    } else {
                        &i.label
                    };
                    (label.clone(), i.detail.clone())
                })
                .collect(),
            selected: state.selected.and_then(|s| s.checked_sub(state.scroll)),
            total: state.items.len(),
        })
    }
}
