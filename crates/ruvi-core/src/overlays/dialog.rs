//! The standard choice dialog: its question, its answers and what the user
//! could read of it.

use std::ops::Range;

/// Draws as a space and isn't one: the braille pattern without dots.
pub const BLANK_PATTERN: char = '\u{2800}';

/// The standard choice dialog: a centered window with a question and a
/// list of answers, like `vim.ui.select` in a picker. One answer is
/// selected; the user moves the selection (keys or mouse wheel), confirms
/// it, picks an answer by its number, shortcut letter or a click, or
/// cancels. The host keeps it in the editor ([`crate::editor::EditorState::set_dialog`])
/// and feeds it [`DialogInput`]s; the renderer draws it on top of everything.
///
/// Nothing but cancelling answers it until the whole question was on the
/// screen ([`DialogSnapshot::shown`]), and every answer too when they scroll
/// with it. A question longer than the screen has keys that only read it, and
/// others that select (decision 0163).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogSnapshot {
    /// The question in a few words.
    pub title: String,
    /// Who asks (`Plugin store`), always drawn; `None` when Ruvi itself does.
    pub asker: Option<String>,
    /// How careful the answer needs to be.
    pub kind: DialogKind,
    /// Paragraphs of the question; the renderer wraps them.
    pub body: Vec<String>,
    /// Which paragraphs are more than a paragraph, in order.
    pub parts: Vec<DialogPart>,
    /// The answers, in order. Never empty.
    pub choices: Vec<DialogChoice>,
    /// Index of the selected answer.
    pub selected: usize,
    /// Index of the answer that cancelling picks.
    pub cancel: usize,
    /// How much of the question the user could read so far.
    reading: Reading,
}

/// What some paragraphs of a question are together. None of their rows can
/// look like a paragraph of the question's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogLook {
    /// A list, under the paragraph before it.
    List,
    /// Facts, one per paragraph: a name, `: ` and what it is. One without a
    /// name goes on with the fact before it.
    Facts,
    /// A page as others will see it: its title, and then Markdown.
    Page,
}

/// The paragraphs in the range, and what they are.
pub type DialogPart = (Range<usize>, DialogLook);

/// How careful the answer to a [`DialogSnapshot`] needs to be. A frontend
/// shows it with a mark and words, never with color alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogKind {
    /// An ordinary question.
    #[default]
    Plain,
    /// A yes lets something run or change things on the user's behalf.
    Caution,
    /// A yes loses something for good.
    Danger,
}

/// The part of a dialog's scrollable region a frontend drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogWindow {
    /// Width the question was wrapped at; other widths have other lines.
    pub width: usize,
    /// Lines of the whole wrapped question.
    pub lines: usize,
    /// Total scrollable rows (`lines` in split mode, or `lines + separator +
    /// choices` when question and choices share one vertical viewport).
    pub total: usize,
    /// First scrollable row drawn.
    pub first: usize,
    /// Scrollable rows drawn.
    pub visible: usize,
}

impl DialogWindow {
    /// Total scrollable rows, never smaller than `lines`.
    const fn scroll_total(self) -> usize {
        if self.total < self.lines {
            self.lines
        } else {
            self.total
        }
    }

    /// Whether question lines and choices share one scrollable viewport.
    const fn is_unified(self) -> bool {
        self.scroll_total() > self.lines
    }

    /// Whether the last scrollable row is in the window.
    const fn at_end(self) -> bool {
        self.first + self.visible >= self.scroll_total()
    }

    /// Whether scrollable row `row` is in the window.
    const fn shows(self, row: usize) -> bool {
        self.first <= row && row < self.first + self.visible
    }
}

/// What was on the screen of a dialog's question.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Reading {
    /// The last window drawn; `None` before the first frame.
    window: Option<DialogWindow>,
    /// Line the next window starts at.
    top: usize,
    /// Scrollable rows shown so far without a gap, from the first one.
    seen: usize,
    /// Every scrollable row was shown: the question, and the answers when
    /// they share its viewport.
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
            done: self.done || seen >= window.scroll_total(),
        }
    }

    /// Moves one row down, never past a row that was not drawn, however
    /// many keys come before a frame.
    fn down(&mut self) {
        let Some(window) = self.window else {
            return;
        };
        let next = DialogWindow {
            first: self.top,
            ..window
        };
        if next.at_end() {
            return;
        }
        let limit = if self.done {
            window.scroll_total().saturating_sub(window.visible)
        } else {
            self.seen
        };
        self.top = (self.top + 1).min(limit);
    }

    /// Moves one row up.
    fn up(&mut self) {
        self.top = self.top.saturating_sub(1);
    }

    /// Adjusts `top` so `row` is visible inside the last drawn window.
    fn follow_row(&mut self, row: usize) {
        let Some(window) = self.window else {
            return;
        };
        if window.visible == 0 {
            return;
        }
        if row < self.top {
            self.top = row;
        } else if row >= self.top + window.visible {
            self.top = row + 1 - window.visible;
        }
        let max_top = window.scroll_total().saturating_sub(window.visible);
        self.top = self.top.min(max_top);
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
    /// Says yes: the host shows the approve key on it
    /// ([`DialogSnapshot::bind_approve`]).
    pub approve: bool,
    /// What happens then, in a few words beside the label; empty for a label
    /// that says it all.
    pub note: String,
    /// Whether its letter and a click pick it before the whole question was
    /// on the screen: only for one that does nothing the question is about.
    pub early: bool,
}

impl DialogChoice {
    /// An answer with a label and an optional shortcut letter.
    #[must_use]
    pub fn new(label: impl Into<String>, shortcut: Option<char>) -> Self {
        Self {
            label: label.into(),
            shortcut,
            approve: false,
            note: String::new(),
            early: false,
        }
    }

    /// The same answer, which says what happens then.
    #[must_use]
    pub fn noted(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// The same answer, before the question was read too.
    #[must_use]
    pub const fn early(mut self) -> Self {
        self.early = true;
        self
    }

    /// The answer the approve key picks: the yes of a question.
    #[must_use]
    pub fn approve(label: impl Into<String>) -> Self {
        Self {
            approve: true,
            ..Self::new(label, None)
        }
    }

    /// Whether typing `letter` picks this answer. The approve key is matched
    /// with its case, so the other case of it approves nothing.
    #[must_use]
    pub fn takes(&self, letter: char) -> bool {
        self.shortcut.is_some_and(|s| {
            if self.approve {
                s == letter
            } else {
                s.to_lowercase().eq(letter.to_lowercase())
            }
        })
    }
}

/// What the user did to a [`DialogSnapshot`], already decoded from keys or
/// the mouse by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogInput {
    /// Read the next line of a question longer than the screen; in any other,
    /// the same as [`DialogInput::SelectNext`].
    Next,
    /// Read the previous line of a question longer than the screen; in any
    /// other, the same as [`DialogInput::SelectPrev`].
    Prev,
    /// Select the next answer (wraps around).
    SelectNext,
    /// Select the previous answer (wraps around).
    SelectPrev,
    /// Answer with the selected choice.
    Confirm,
    /// Answer with the cancel choice.
    Cancel,
    /// Answer with the choice at this index (a click).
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
            asker: None,
            kind: DialogKind::Plain,
            body,
            parts: Vec::new(),
            choices,
            selected: cancel,
            cancel,
            reading: Reading::default(),
        }
    }

    /// The same dialog with the paragraphs of each of `lists` as a list.
    #[must_use]
    pub fn with_lists(self, lists: Vec<Range<usize>>) -> Self {
        let lists = lists.into_iter().map(|list| (list, DialogLook::List));
        self.with_parts(lists.collect())
    }

    /// The same dialog with `parts`, which don't overlap.
    #[must_use]
    pub fn with_parts(mut self, parts: Vec<DialogPart>) -> Self {
        self.parts = parts;
        self
    }

    /// The same dialog with the answer at `selected` selected first.
    #[must_use]
    pub fn select(mut self, selected: usize) -> Self {
        self.selected = selected.min(self.choices.len().saturating_sub(1));
        self
    }

    /// The same dialog, asked by `asker`.
    #[must_use]
    pub fn asked_by(mut self, asker: impl Into<String>) -> Self {
        self.asker = Some(asker.into());
        self
    }

    /// The same dialog as a question of `kind`.
    #[must_use]
    pub const fn of_kind(mut self, kind: DialogKind) -> Self {
        self.kind = kind;
        self
    }

    /// Gives the approve answer `key`, which no other answer keeps.
    pub fn bind_approve(&mut self, key: char) {
        if !self.choices.iter().any(|c| c.approve) {
            return;
        }
        for choice in &mut self.choices {
            if choice.approve {
                choice.shortcut = Some(key);
            } else if choice
                .shortcut
                .is_some_and(|s| s.eq_ignore_ascii_case(&key))
            {
                choice.shortcut = None;
            }
        }
    }

    /// First row to draw of a scrollable dialog region of `total` rows (whose
    /// first `lines` rows are the wrapped question at `width`), when `visible`
    /// rows fit. Another width starts over, because its lines are not the ones
    /// the user read.
    #[must_use]
    pub fn first_row(&self, width: usize, lines: usize, total: usize, visible: usize) -> usize {
        let same_lines = self
            .reading
            .window
            .is_some_and(|w| (w.width, w.lines) == (width, lines));
        if same_lines {
            let max_top = total.max(lines).saturating_sub(visible);
            self.reading.top.min(max_top)
        } else {
            0
        }
    }

    /// First line to draw of a question wrapped into `lines` lines at
    /// `width`, when `visible` of them fit. Another width starts over,
    /// because its lines are not the ones the user read.
    #[must_use]
    pub fn first_line(&self, width: usize, lines: usize, visible: usize) -> usize {
        self.first_row(width, lines, lines, visible)
    }

    /// Records what a frame showed. The host calls it after every frame.
    pub fn shown(&mut self, window: DialogWindow) {
        self.reading = self.reading.after(window);
    }

    /// Whether the dialog takes an answer once `window` is on the screen:
    /// the user could read the whole question and the answers under it.
    #[must_use]
    pub fn answerable_with(&self, window: DialogWindow) -> bool {
        self.reading.after(window).done
    }

    /// Applies `input`. Unknown shortcuts, numbers out of range and answers
    /// to a question that was not shown whole leave the dialog open and
    /// unchanged. Confirming an answer scrolled off the screen only brings it
    /// back.
    pub fn input(&mut self, input: DialogInput) -> DialogOutcome {
        let len = self.choices.len();
        if len == 0 {
            return DialogOutcome::Open;
        }
        if !self.reading.done && !self.may_come_early(input) {
            return DialogOutcome::Open;
        }
        match input {
            DialogInput::Next if self.reads() => self.reading.down(),
            DialogInput::Prev if self.reads() => self.reading.up(),
            DialogInput::Next | DialogInput::SelectNext => self.select_step(1),
            DialogInput::Prev | DialogInput::SelectPrev => self.select_step(len - 1),
            DialogInput::Confirm => {
                let selected = self.selected.min(len - 1);
                if self.selected_on_screen(selected) {
                    return DialogOutcome::Chosen(selected);
                }
            }
            DialogInput::Cancel => return DialogOutcome::Chosen(self.cancel),
            DialogInput::Pick(index) if index < len => return DialogOutcome::Chosen(index),
            DialogInput::Pick(_) => {}
            DialogInput::Shortcut(letter) => {
                let found = self.choices.iter().position(|c| c.takes(letter));
                if let Some(index) = found {
                    return DialogOutcome::Chosen(index);
                }
            }
        }
        DialogOutcome::Open
    }

    /// Whether `input` works before the whole question was on the screen: one
    /// that reads or cancels does, and one that picks an early answer.
    fn may_come_early(&self, input: DialogInput) -> bool {
        let early = |choice: Option<&DialogChoice>| choice.is_some_and(|it| it.early);
        match input {
            DialogInput::Confirm => false,
            DialogInput::Pick(index) => early(self.choices.get(index)),
            DialogInput::Shortcut(key) => early(self.choices.iter().find(|it| it.takes(key))),
            _ => true,
        }
    }

    /// Whether the last frame drew the answer at `selected`; if not, scrolls
    /// to it. Answers outside the scrollable region are always drawn.
    fn selected_on_screen(&mut self, selected: usize) -> bool {
        let Some(window) = self.reading.window.filter(|w| w.is_unified()) else {
            return true;
        };
        let row = window.scroll_total().saturating_sub(self.choices.len()) + selected;
        let shown = window.shows(row);
        self.reading.follow_row(row);
        shown
    }

    /// Whether the keys that move read the question: it is longer than the
    /// screen, or was not drawn yet. They never select there, because a key
    /// too many at its end would leave the safe answer.
    fn reads(&self) -> bool {
        let whole = |window: DialogWindow| window.visible >= window.scroll_total();
        !self.reading.window.is_some_and(whole)
    }

    /// Selects the answer `by` places on, once the question was read.
    fn select_step(&mut self, by: usize) {
        if !self.reading.done {
            return;
        }
        let len = self.choices.len();
        self.selected = (self.selected + by) % len;
        if let Some(window) = self.reading.window.filter(|w| w.is_unified()) {
            let first = window.scroll_total().saturating_sub(len);
            self.reading.follow_row(first + self.selected);
        }
    }
}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
