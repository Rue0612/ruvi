//! The standard choice dialog: its question, its answers and what the user
//! could read of it.

/// The standard choice dialog: a centered window with a question and a
/// list of answers, like `vim.ui.select` in a picker. One answer is
/// selected; the user moves the selection (keys or mouse wheel), confirms
/// it, picks an answer by its number, shortcut letter or a click, or
/// cancels. The host keeps it in the editor ([`crate::editor::EditorState::set_dialog`])
/// and feeds it [`DialogInput`]s; the renderer draws it on top of everything.
///
/// Nothing but cancelling answers it until the whole question was on the
/// screen ([`DialogSnapshot::shown`]). A question longer than the screen
/// scrolls with the keys that move the selection.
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
    /// How much of the question the user could read so far.
    reading: Reading,
}

/// The part of a dialog's question a frontend drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogWindow {
    /// Width the question was wrapped at; other widths have other lines.
    pub width: usize,
    /// Lines of the whole wrapped question.
    pub lines: usize,
    /// First line drawn.
    pub first: usize,
    /// Lines drawn.
    pub visible: usize,
}

impl DialogWindow {
    /// Whether the last line of the question is in the window.
    const fn at_end(self) -> bool {
        self.first + self.visible >= self.lines
    }
}

/// What was on the screen of a dialog's question.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Reading {
    /// The last window drawn; `None` before the first frame.
    window: Option<DialogWindow>,
    /// Line the next window starts at.
    top: usize,
    /// Lines shown so far without a gap, from the first one.
    seen: usize,
    /// Every line was shown.
    done: bool,
}

impl Reading {
    /// This reading once `window` is on the screen.
    fn after(self, window: DialogWindow) -> Self {
        let same_lines = self
            .window
            .is_some_and(|w| (w.width, w.lines) == (window.width, window.lines));
        let before = if same_lines { self.seen } else { 0 };
        let seen = if window.first <= before {
            before.max(window.first + window.visible)
        } else {
            before
        };
        Self {
            window: Some(window),
            top: window.first,
            seen,
            done: self.done || seen >= window.lines,
        }
    }

    /// Moves one line down. `false` at the end of the question. Never past
    /// a line that was not drawn, however many keys come before a frame.
    fn down(&mut self) -> bool {
        let Some(window) = self.window else {
            return false;
        };
        let next = DialogWindow {
            first: self.top,
            ..window
        };
        if next.at_end() {
            return false;
        }
        self.top = (self.top + 1).min(self.seen);
        true
    }

    /// Moves one line up. `false` at the start of the question.
    fn up(&mut self) -> bool {
        let moved = self.top > 0;
        self.top = self.top.saturating_sub(1);
        moved
    }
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
    /// Read the next line of a long question, or select the next answer
    /// (wraps around) at its end.
    Next,
    /// Select the previous answer (wraps around), or read the previous line
    /// of a long question from the first answer.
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
    /// A dialog with the `cancel` answer selected (safe by default).
    /// `cancel` is clamped to the last answer. Call [`DialogSnapshot::select`]
    /// to request another initial focus. `choices` must not be empty.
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
            selected: cancel,
            cancel,
            reading: Reading::default(),
        }
    }

    /// The same dialog with the answer at `selected` selected first.
    #[must_use]
    pub fn select(mut self, selected: usize) -> Self {
        self.selected = selected.min(self.choices.len().saturating_sub(1));
        self
    }

    /// First line to draw of a question wrapped into `lines` lines at
    /// `width`, when `visible` of them fit. Another width starts over,
    /// because its lines are not the ones the user read.
    #[must_use]
    pub fn first_line(&self, width: usize, lines: usize, visible: usize) -> usize {
        let same_lines = self
            .reading
            .window
            .is_some_and(|w| (w.width, w.lines) == (width, lines));
        if same_lines {
            self.reading.top.min(lines.saturating_sub(visible))
        } else {
            0
        }
    }

    /// Records what a frame showed. The host calls it after every frame.
    pub fn shown(&mut self, window: DialogWindow) {
        self.reading = self.reading.after(window);
    }

    /// Whether the dialog takes an answer once `window` is on the screen:
    /// the user could read the whole question.
    #[must_use]
    pub fn answerable_with(&self, window: DialogWindow) -> bool {
        self.reading.after(window).done
    }

    /// Applies `input`. Unknown shortcuts, numbers out of range and answers
    /// to a question that was not shown whole leave the dialog open and
    /// unchanged.
    pub fn input(&mut self, input: DialogInput) -> DialogOutcome {
        let len = self.choices.len();
        if len == 0 {
            return DialogOutcome::Open;
        }
        let answers = matches!(
            input,
            DialogInput::Confirm | DialogInput::Pick(_) | DialogInput::Shortcut(_)
        );
        if answers && !self.reading.done {
            return DialogOutcome::Open;
        }
        match input {
            DialogInput::Next if self.reading.down() => {}
            DialogInput::Prev if self.selected == 0 && self.reading.up() => {}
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

    /// A whole question of `lines` lines, or the part from `first`.
    fn window(lines: usize, first: usize, visible: usize) -> DialogWindow {
        DialogWindow {
            width: 40,
            lines,
            first,
            visible,
        }
    }

    /// Draws `visible` lines of a question of `lines` lines, as a frame does.
    fn draw(d: &mut DialogSnapshot, lines: usize, visible: usize) {
        let first = d.first_line(40, lines, visible);
        d.shown(window(lines, first, visible));
    }

    const ANSWERS: [DialogInput; 3] = [
        DialogInput::Confirm,
        DialogInput::Pick(0),
        DialogInput::Shortcut('y'),
    ];

    fn takes_answers(d: &DialogSnapshot) -> bool {
        let taken = ANSWERS.map(|input| d.clone().input(input) != DialogOutcome::Open);
        assert!(taken.iter().all(|t| *t == taken[0]), "{taken:?}");
        taken[0]
    }

    #[test]
    fn a_question_takes_answers_only_after_its_last_line_was_drawn() {
        let mut d = yes_no();
        assert!(!takes_answers(&d), "nothing was drawn yet");
        draw(&mut d, 5, 3);
        assert!(!takes_answers(&d));
        d.input(DialogInput::Next);
        draw(&mut d, 5, 3);
        assert!(!takes_answers(&d));
        d.input(DialogInput::Next);
        assert!(!takes_answers(&d), "the last line is not on the screen yet");
        draw(&mut d, 5, 3);
        assert!(takes_answers(&d));
        assert_eq!(d.selected, 1, "reading does not move the selection");
        // Going back up from the first answer scrolls the question and keeps it answerable.
        d.input(DialogInput::Prev);
        assert_eq!(d.selected, 0);
        d.input(DialogInput::Prev);
        draw(&mut d, 5, 3);
        assert_eq!(d.first_line(40, 5, 3), 1);
        assert!(takes_answers(&d));
    }

    #[test]
    fn cancelling_always_works() {
        let mut d = yes_no();
        assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
        draw(&mut d, 5, 3);
        assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
    }

    #[test]
    fn keys_between_two_frames_never_skip_a_line() {
        let mut d = yes_no();
        draw(&mut d, 20, 2);
        for _ in 0..30 {
            d.input(DialogInput::Next);
        }
        assert_eq!(d.first_line(40, 20, 2), 2);
        assert!(!takes_answers(&d));
    }

    #[test]
    fn a_new_width_starts_the_question_over() {
        let mut d = yes_no();
        draw(&mut d, 5, 3);
        d.input(DialogInput::Next);
        assert_eq!(d.first_line(30, 8, 3), 0);
        d.shown(DialogWindow {
            width: 30,
            ..window(8, 0, 3)
        });
        assert!(!takes_answers(&d));
        // A window that starts after a line nobody saw does not count.
        d.shown(DialogWindow {
            width: 30,
            ..window(8, 5, 3)
        });
        assert!(!takes_answers(&d));
    }

    #[test]
    fn new_selects_clamped_cancel_and_select_overrides_it() {
        let mut d = yes_no();
        assert_eq!(d.selected, 1);
        draw(&mut d, 1, 1);
        assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));

        let clamped = DialogSnapshot::new(
            "Clamped",
            vec!["q".into()],
            vec![
                DialogChoice::new("One", None),
                DialogChoice::new("Two", None),
            ],
            99,
        );
        assert_eq!(clamped.cancel, 1);
        assert_eq!(clamped.selected, 1);

        let explicit = yes_no().select(0);
        assert_eq!(explicit.selected, 0);
    }

    #[test]
    fn moving_wraps_and_confirm_answers_with_the_selection() {
        let mut d = yes_no();
        draw(&mut d, 1, 1);
        assert_eq!(d.selected, 1);
        assert_eq!(d.input(DialogInput::Next), DialogOutcome::Open);
        assert_eq!(d.selected, 0, "wraps forward");
        d.input(DialogInput::Next);
        assert_eq!(d.selected, 1);
        d.input(DialogInput::Prev);
        assert_eq!(d.selected, 0);
        d.input(DialogInput::Prev);
        assert_eq!(d.selected, 1, "wraps backward");
        assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));
    }

    #[test]
    fn shortcuts_numbers_and_cancel_answer_at_once() {
        let mut d = yes_no();
        draw(&mut d, 1, 1);
        assert_eq!(
            d.input(DialogInput::Shortcut('Y')),
            DialogOutcome::Chosen(0)
        );
        assert_eq!(d.input(DialogInput::Shortcut('x')), DialogOutcome::Open);
        assert_eq!(d.input(DialogInput::Pick(1)), DialogOutcome::Chosen(1));
        assert_eq!(d.input(DialogInput::Pick(7)), DialogOutcome::Open);
        assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
        assert_eq!(d.selected, 1, "answering does not move the selection");
    }
}
