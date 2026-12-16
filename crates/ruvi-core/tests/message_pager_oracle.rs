//! Message area parity with Neovim: the bottom rows of a 20x8 screen recorded
//! from Neovim 0.13.0 (`nvim --clean`, `LC_ALL=C`) after `:echo` of each
//! message, read back with `screenstring()` from a timer while the hit-enter
//! or more prompt waited. Keys were typed into the terminal before the screen
//! was read. Trailing blanks are trimmed.
//!
//! To re-record a case, run in a 20x8 pty (`stty cols 20 rows 8`):
//! `nvim --clean -i NONE -S probe.vim`, where `probe.vim` starts a 100 ms
//! timer that echoes the message and a later one that writes
//! `map(range(1, &lines), {_, r -> join(map(range(1, &columns),
//! {_, c -> screenstring(r, c)}), '')})` to a file and quits.

use std::borrow::Cow;

use ruvi_core::message_pager::{MessageLayout, MessagePager, MessagePrompt, PagerScroll};

const COLS: usize = 20;
const ROWS: usize = 8;

/// Neovim's `:echo` draws text as is; the sanitizer is the frontend's job.
fn keep(text: &str) -> Cow<'_, str> {
    Cow::Borrowed(text)
}

fn twelve_lines() -> String {
    (1..=12)
        .map(|n| format!("l{n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The message area's rows, bottom-aligned like Neovim's, trailing blanks trimmed.
fn screen(message: &str, steps: &[PagerScroll]) -> (MessagePrompt, Vec<String>) {
    let layout = MessageLayout::new(message, COLS, keep);
    let mut pager = MessagePager::default();
    for &step in steps {
        pager.scroll(message, &layout, ROWS, step);
    }
    let view = layout.view(pager.top_for(message), ROWS);
    let rows = view
        .rows
        .iter()
        .chain(view.prompt_rows)
        .map(|row| row.trim_end().to_owned())
        .collect();
    (view.prompt, rows)
}

fn assert_screen(message: &str, steps: &[PagerScroll], prompt: MessagePrompt, nvim: &[&str]) {
    let (got_prompt, got_rows) = screen(message, steps);
    assert_eq!(got_prompt, prompt, "prompt for {message:?} after {steps:?}");
    assert_eq!(got_rows, nvim, "rows for {message:?} after {steps:?}");
}

const HIT_ENTER_20: [&str; 2] = ["Press ENTER or type", "command to continue"];

#[test]
fn a_short_message_stays_on_the_command_row() {
    assert_screen("short", &[], MessagePrompt::None, &["short"]);
}

#[test]
fn a_long_message_wraps_and_asks_to_hit_enter() {
    let mut nvim = vec!["abcdefghijklmnopqrst", "uvwxyz0123456789"];
    nvim.extend(HIT_ENTER_20);
    let message = "abcdefghijklmnopqrstuvwxyz0123456789";
    assert_screen(message, &[], MessagePrompt::HitEnter, &nvim);
}

#[test]
fn a_message_filling_the_last_column_asks_to_hit_enter() {
    let mut nvim = vec!["exactly-twenty-chars"];
    nvim.extend(HIT_ENTER_20);
    assert_screen("exactly-twenty-chars", &[], MessagePrompt::HitEnter, &nvim);
}

#[test]
fn embedded_newlines_start_new_rows() {
    let mut nvim = vec!["a", "b"];
    nvim.extend(HIT_ENTER_20);
    assert_screen("a\nb", &[], MessagePrompt::HitEnter, &nvim);
}

#[test]
fn a_message_that_just_fits_is_shown_whole() {
    let message = "l1\nl2\nl3\nl4\nl5\nl6";
    let mut nvim = vec!["l1", "l2", "l3", "l4", "l5", "l6"];
    nvim.extend(HIT_ENTER_20);
    assert_screen(message, &[], MessagePrompt::HitEnter, &nvim);
}

#[test]
fn one_row_too_many_scrolls_the_top_row_away() {
    // Seven rows fit above a one-row prompt, so Neovim skips the more prompt
    // and scrolls `l1` off when the two-row hit-enter prompt is drawn.
    let message = "l1\nl2\nl3\nl4\nl5\nl6\nl7";
    let mut nvim = vec!["l2", "l3", "l4", "l5", "l6", "l7"];
    nvim.extend(HIT_ENTER_20);
    assert_screen(message, &[], MessagePrompt::HitEnter, &nvim);
}

#[test]
fn a_message_taller_than_the_screen_pages_with_the_more_prompt() {
    let nvim = ["l1", "l2", "l3", "l4", "l5", "l6", "l7", "-- More --"];
    assert_screen(&twelve_lines(), &[], MessagePrompt::More, &nvim);
}

#[test]
fn space_on_the_more_prompt_shows_the_last_page() {
    let mut nvim = vec!["l7", "l8", "l9", "l10", "l11", "l12"];
    nvim.extend(HIT_ENTER_20);
    let steps = [PagerScroll::PageDown];
    assert_screen(&twelve_lines(), &steps, MessagePrompt::HitEnter, &nvim);
    // `G` lands on the same screen.
    assert_screen(
        &twelve_lines(),
        &[PagerScroll::Bottom],
        MessagePrompt::HitEnter,
        &nvim,
    );
}

#[test]
fn enter_on_the_more_prompt_scrolls_one_row() {
    // Neovim also prints its key hint after `-- More --` here, cut to
    // "-- More -- SPACE/d/j"; Ruvi keeps the plain prompt.
    let nvim = ["l2", "l3", "l4", "l5", "l6", "l7", "l8", "-- More --"];
    let steps = [PagerScroll::LineDown];
    assert_screen(&twelve_lines(), &steps, MessagePrompt::More, &nvim);
}
