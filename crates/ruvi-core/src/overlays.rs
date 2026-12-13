//! Snapshots of the two overlays the host fills and the renderer draws on
//! top of everything else: the work progress window in the bottom-right
//! corner (language server `$/progress`, like fidget.nvim) and the
//! standard choice dialog in the middle of the screen.

/// The progress window: one group per source (a language server), oldest
/// first. Empty groups are never sent; no window is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    /// Groups, oldest first.
    pub groups: Vec<ProgressGroup>,
    /// Which spinner frame to draw; the renderer wraps it around.
    pub frame: usize,
}

/// The work one source reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressGroup {
    /// Who does the work (`rust_analyzer`).
    pub name: String,
    /// Items, oldest first.
    pub items: Vec<ProgressItem>,
}

impl ProgressGroup {
    /// Whether every item finished (the group shows a done icon).
    #[must_use]
    pub fn done(&self) -> bool {
        self.items.iter().all(|item| item.done)
    }
}

/// One piece of work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressItem {
    /// Short name of the work (`cargo clippy`).
    pub title: String,
    /// Detail and percentage, ready to show (`3/12: ruvi-core (25%)`).
    pub message: String,
    /// Finished; it stays a moment before it leaves the window.
    pub done: bool,
}

/// The standard choice dialog: a centered window with a question and a
/// list of answers, like `vim.ui.select` in a picker. One answer is
/// selected; the user moves the selection (keys or mouse wheel), confirms
/// it, picks an answer by its number, shortcut letter or a click, or
/// cancels. The host keeps it in the editor ([`crate::editor::EditorState::set_dialog`])
/// and feeds it [`DialogInput`]s; the renderer draws it on top of everything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogSnapshot {
    /// Border title.
    pub title: String,
    /// Paragraphs of the question; the renderer wraps them.
    pub body: Vec<String>,
    /// The answers, in order. Never empty.
    pub choices: Vec<DialogChoice>,
    /// Index of the selected answer.
    pub selected: usize,
    /// Index of the answer that cancelling picks.
    pub cancel: usize,
}

/// One answer of a [`DialogSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogChoice {
    /// What it does (`Trust`).
    pub label: String,
    /// Letter that picks it at once (`y`), matched without case. `j`, `k`
    /// and `q` move and cancel in every dialog, so they never work here.
    pub shortcut: Option<char>,
}

impl DialogChoice {
    /// An answer with a label and an optional shortcut letter.
    #[must_use]
    pub fn new(label: impl Into<String>, shortcut: Option<char>) -> Self {
        Self {
            label: label.into(),
            shortcut,
        }
    }
}

/// What the user did to a [`DialogSnapshot`], already decoded from keys or
/// the mouse by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogInput {
    /// Select the next answer (wraps around).
    Next,
    /// Select the previous answer (wraps around).
    Prev,
    /// Answer with the selected choice.
    Confirm,
    /// Answer with the cancel choice.
    Cancel,
    /// Answer with the choice at this index (a number key or a click).
    Pick(usize),
    /// Answer with the choice whose shortcut is this letter.
    Shortcut(char),
}

/// Result of feeding a [`DialogInput`] to a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogOutcome {
    /// Still open (the selection may have moved).
    Open,
    /// Answered with the choice at this index; the host closes it.
    Chosen(usize),
}

impl DialogSnapshot {
    /// A dialog with the first answer selected. `cancel` is clamped to the
    /// last answer. `choices` must not be empty.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        body: Vec<String>,
        choices: Vec<DialogChoice>,
        cancel: usize,
    ) -> Self {
        debug_assert!(!choices.is_empty(), "a dialog needs at least one answer");
        let cancel = cancel.min(choices.len().saturating_sub(1));
        Self {
            title: title.into(),
            body,
            choices,
            selected: 0,
            cancel,
        }
    }

    /// Applies `input`. Unknown shortcuts and numbers out of range leave the
    /// dialog open and unchanged.
    pub fn input(&mut self, input: DialogInput) -> DialogOutcome {
        let len = self.choices.len();
        if len == 0 {
            return DialogOutcome::Open;
        }
        match input {
            DialogInput::Next => self.selected = (self.selected + 1) % len,
            DialogInput::Prev => self.selected = (self.selected + len - 1) % len,
            DialogInput::Confirm => return DialogOutcome::Chosen(self.selected.min(len - 1)),
            DialogInput::Cancel => return DialogOutcome::Chosen(self.cancel),
            DialogInput::Pick(index) if index < len => return DialogOutcome::Chosen(index),
            DialogInput::Pick(_) => {}
            DialogInput::Shortcut(letter) => {
                let found = self.choices.iter().position(|choice| {
                    choice
                        .shortcut
                        .is_some_and(|s| s.to_lowercase().eq(letter.to_lowercase()))
                });
                if let Some(index) = found {
                    return DialogOutcome::Chosen(index);
                }
            }
        }
        DialogOutcome::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yes_no() -> DialogSnapshot {
        DialogSnapshot::new(
            "Trust this folder?",
            vec!["question".into()],
            vec![
                DialogChoice::new("Trust", Some('y')),
                DialogChoice::new("Not now", Some('n')),
            ],
            1,
        )
    }

    #[test]
    fn moving_wraps_and_confirm_answers_with_the_selection() {
        let mut d = yes_no();
        assert_eq!(d.selected, 0);
        assert_eq!(d.input(DialogInput::Next), DialogOutcome::Open);
        assert_eq!(d.selected, 1);
        d.input(DialogInput::Next);
        assert_eq!(d.selected, 0, "wraps forward");
        d.input(DialogInput::Prev);
        assert_eq!(d.selected, 1, "wraps backward");
        assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));
    }

    #[test]
    fn shortcuts_numbers_and_cancel_answer_at_once() {
        let mut d = yes_no();
        assert_eq!(
            d.input(DialogInput::Shortcut('Y')),
            DialogOutcome::Chosen(0)
        );
        assert_eq!(d.input(DialogInput::Shortcut('x')), DialogOutcome::Open);
        assert_eq!(d.input(DialogInput::Pick(1)), DialogOutcome::Chosen(1));
        assert_eq!(d.input(DialogInput::Pick(7)), DialogOutcome::Open);
        assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
        assert_eq!(d.selected, 0, "answering does not move the selection");
    }
}
