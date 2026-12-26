//! The word `preview` that the preview tab types next to its mark when a file
//! enters it, holds, and erases (decision 0048). A key skips it, the mouse
//! over the tab shows it whole, and with the animation off it stays.
//!
//! The core only keeps how much of the word shows and when that next changes,
//! so every frontend draws the same, and nothing wakes once it is erased.

use std::time::{Duration, Instant};

use super::{BufferId, EditorState};

/// The word the preview tab types.
pub const PREVIEW_WORD: &str = "preview";
/// Time to type one letter.
const TYPE_LETTER: Duration = Duration::from_millis(60);
/// Time to erase one letter.
const ERASE_LETTER: Duration = Duration::from_millis(40);

/// Where the animation is.
#[derive(Debug, Default)]
pub(super) struct PreviewWord {
    animate: bool,
    hold: Duration,
    /// The file the animation last ran for.
    file: Option<BufferId>,
    /// When it started. `None` once it ended or was skipped.
    started: Option<Instant>,
    letters: usize,
    /// When `letters` next changes.
    next: Option<Instant>,
}

/// The letters showing `elapsed` after the start, and how long after the start
/// that changes. `None` once the word is erased.
fn frame(elapsed: Duration, hold: Duration) -> Option<(usize, Duration)> {
    let word = PREVIEW_WORD.len();
    let whole = times(TYPE_LETTER, word);
    if elapsed < whole {
        let typed = steps(elapsed, TYPE_LETTER);
        return Some((typed, times(TYPE_LETTER, typed + 1)));
    }
    let held = whole.saturating_add(hold);
    if elapsed < held {
        return Some((word, held));
    }
    let erased = steps(elapsed.saturating_sub(held), ERASE_LETTER) + 1;
    (erased < word).then(|| {
        let change = held.saturating_add(times(ERASE_LETTER, erased));
        (word - erased, change)
    })
}

/// Whole steps of `step` in `time`.
fn steps(time: Duration, step: Duration) -> usize {
    usize::try_from(time.as_nanos() / step.as_nanos()).unwrap_or(usize::MAX)
}

fn times(step: Duration, count: usize) -> Duration {
    step.saturating_mul(u32::try_from(count).unwrap_or(u32::MAX))
}

impl EditorState {
    /// Sets whether the preview tab's word is animated, and how long it then
    /// stays whole. Without animation it always shows.
    pub fn set_preview_word(&mut self, animate: bool, hold: Duration) {
        self.preview_word.animate = animate;
        self.preview_word.hold = hold;
    }

    /// Brings the preview tab's word to `now`, starting it for a file that
    /// just entered the tab. Returns `true` when its letters changed.
    pub fn advance_preview_word(&mut self, now: Instant) -> bool {
        let file = self.unsaved.preview.filter(|&id| self.is_preview(id));
        let word = &mut self.preview_word;
        if word.file != file {
            word.file = file;
            word.started = file.filter(|_| word.animate).map(|_| now);
        }
        let shown = word.started.and_then(|started| {
            let (letters, change) = frame(now.saturating_duration_since(started), word.hold)?;
            Some((letters, started.checked_add(change)))
        });
        if shown.is_none() {
            word.started = None;
        }
        let (letters, next) = shown.unwrap_or((0, None));
        word.next = next;
        std::mem::replace(&mut word.letters, letters) != letters
    }

    /// Ends the animation, as any key does. The next
    /// [`Self::advance_preview_word`] reports the change.
    pub fn skip_preview_word(&mut self) {
        self.preview_word.started = None;
    }

    /// The part of the word on a preview tab the mouse is over or not.
    pub(super) fn preview_word_shown(&self, hovered: bool) -> &'static str {
        let word = &self.preview_word;
        if hovered || !word.animate {
            PREVIEW_WORD
        } else {
            &PREVIEW_WORD[..word.letters]
        }
    }

    /// How long after `now` the next timed change of the screen is due: a
    /// letter of the preview tab's word, or the end of the yank flash. `None`
    /// at rest.
    #[must_use]
    pub fn animation_wait(&self, now: Instant) -> Option<Duration> {
        [self.preview_word.next, self.yank_flash_deadline()]
            .into_iter()
            .flatten()
            .min()
            .map(|due| due.saturating_duration_since(now))
    }
}

#[cfg(test)]
#[path = "preview_word_tests.rs"]
mod tests;
