//! The list of a project's open pull requests (decision 0092): a heading
//! with the filters, a card for each one and a note below them, drawn with
//! theme colors only (AGENTS.md rule 4).

use std::borrow::Cow;

use ruvi_core::layout::Rect;

use crate::ui::PluginRole;
use crate::ui::block_row::{BlockRow, card_block_row};
use crate::ui::flow::layers::{pill_width, render_pill};
use crate::ui::flow::map::clear;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::overlays::{Span, width};
use crate::ui::render::UiTheme;
use crate::ui::review::{ACCEPTED_GLYPH, PENDING_GLYPH, REJECTED_GLYPH};

/// Rows above the cards: the heading and an empty one, which the filters
/// take when the heading leaves no room.
const HEADER_ROWS: u16 = 2;
/// Rows of a card.
const CARD_ROWS: u16 = 3;
/// Rows from a card to the next one.
const CARD_STEP: u16 = CARD_ROWS + 1;
/// The row of the note.
const NOTE_ROWS: u16 = 1;
/// Columns from the left edge of a card to its number, with its bar.
const NUMBER_INSET: u16 = 2;
/// Columns between two texts of a row, and between two filters.
const GAP: usize = 2;
const PILL_GAP: usize = 1;
/// Between two parts of a sentence.
const SEPARATOR: &str = " · ";

/// Said after a base that is not the usual one.
const OTHER_BASE: &str = ", not the default branch";

/// How far the user is in reading a pull request: the steps of an explained
/// one, or the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullProgress {
    NotOpened,
    Opened {
        /// They look good.
        good: usize,
        /// They need a change.
        bad: usize,
        /// Not read yet.
        left: usize,
        /// Whether it changed since.
        has_new_commits: bool,
    },
}

/// One pull request, with its texts ready to show.
#[derive(Clone, Debug)]
pub struct PullCard<'a> {
    pub number: u32,
    pub title: Cow<'a, str>,
    pub author: Cow<'a, str>,
    /// A word on what it is, when the filter doesn't say it.
    pub kind: Option<&'static str>,
    /// The branch it goes into.
    pub base: Cow<'a, str>,
    /// Whether that is the branch that the project works on.
    pub is_usual_base: bool,
    /// When it last changed.
    pub age: String,
    /// The steps that its author explains it in.
    pub steps: Option<usize>,
    pub reading: PullProgress,
}

/// What the list shows.
#[derive(Clone, Debug)]
pub struct PullListView<'a> {
    pub heading: String,
    /// The name of each filter, and whether it is the one in use.
    pub filters: Vec<(String, bool)>,
    pub cards: Vec<PullCard<'a>>,
    /// The place of the selected card in `cards`.
    pub selected: usize,
    /// The first card on the screen.
    pub first: usize,
    /// Said below the cards.
    pub note: String,
    /// Said in place of the cards.
    pub words: Option<Cow<'a, str>>,
}

/// What is under a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullListHit {
    /// A filter, by its place.
    Filter(usize),
    /// A card, by its place in [`PullListView::cards`].
    Card(usize),
}

/// How many cards `area` has room for; one at least.
#[must_use]
pub fn cards_that_fit(area: Rect) -> usize {
    let room = area.height.saturating_sub(HEADER_ROWS + NOTE_ROWS);
    usize::from(room / CARD_STEP).max(1)
}

fn columns(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// The filters that fit, from the left: the place of each one, its row, and
/// its first and last column.
fn place_filters(view: &PullListView<'_>, area: Rect) -> Vec<(usize, u16, u16, u16)> {
    let widths = view.filters.iter().map(|(name, _)| pill_width(name));
    let widths: Vec<usize> = widths.collect();
    let all = widths.iter().map(|w| w + PILL_GAP).sum::<usize>();
    let beside = width(&view.heading) + GAP;
    let (row, start) = if beside + all <= usize::from(area.width) + PILL_GAP {
        (area.row, beside)
    } else {
        (area.row + 1, 0)
    };
    let mut at = start;
    let mut placed = Vec::new();
    for (i, w) in widths.into_iter().enumerate() {
        if at + w > usize::from(area.width) {
            break;
        }
        let from = area.col + columns(at);
        placed.push((i, row, from, from + columns(w)));
        at += w + PILL_GAP;
    }
    placed
}

/// The place and the first row of each card on the screen.
fn place_cards(view: &PullListView<'_>, area: Rect) -> impl Iterator<Item = (usize, u16)> {
    let shown = view.first..view.cards.len();
    let first_row = area.row + HEADER_ROWS;
    shown
        .take(cards_that_fit(area))
        .zip((first_row..).step_by(usize::from(CARD_STEP)))
}

/// Writes on the rows of an area, and nowhere else.
struct Page<'a> {
    grid: &'a mut CellGrid,
    area: Rect,
    theme: &'a UiTheme,
}

impl Page<'_> {
    /// Writes `spans` from column `col` of the area, up to `end`.
    fn put(&mut self, row: u16, (col, end): (u16, u16), spans: &[Span], look: BlockRow) {
        let end = end.min(self.area.width);
        if row >= self.area.row + self.area.height || col >= end {
            return;
        }
        let max = usize::from(end - col);
        look.put(self.grid, (row, self.area.col + col), spans, max);
    }

    fn muted(&self, look: BlockRow) -> Color {
        self.theme.muted_on(look.bg)
    }

    /// The three rows of `card`, with its texts from column `text`.
    fn card(&mut self, card: &PullCard<'_>, row: u16, text: u16, is_selected: bool) {
        let theme = self.theme;
        let width_all = self.area.width;
        let mut look = BlockRow::plain(theme.bg);
        for row in row..(row + CARD_ROWS).min(self.area.row + self.area.height) {
            let state = (is_selected, false);
            look = card_block_row(self.grid, row, self.area, state, theme);
        }
        let number = [bold(format!("#{}", card.number), theme.dialog_key_fg)];
        self.put(row, (NUMBER_INSET, text), &number, look);
        let age = width_all.saturating_sub(columns(width(&card.age)) + 1);
        // Without room for both, the title counts.
        let is_age_shown = age > text + columns(GAP);
        let end = if is_age_shown {
            age - columns(GAP)
        } else {
            width_all
        };
        self.put(
            row,
            (text, end),
            &[bold(card.title.as_ref(), theme.fg)],
            look,
        );
        if is_age_shown {
            let age_span = [span(card.age.as_str(), self.muted(look))];
            self.put(row, (age, width_all), &age_span, look);
        }
        self.put(row + 1, (text, width_all), &self.origin(card, look), look);
        self.put(row + 2, (text, width_all), &self.progress(card, look), look);
    }

    /// Who made it, and where it goes.
    fn origin(&self, card: &PullCard<'_>, look: BlockRow) -> Vec<Span> {
        let base = if card.is_usual_base {
            span(card.base.as_ref(), self.theme.fg)
        } else {
            // In words too: the selected card has one color.
            let warn = self.theme.plugin_fg(PluginRole::Warn);
            bold(format!("{}{OTHER_BASE}", card.base), warn)
        };
        let mut spans = vec![
            span(format!("by {} into ", card.author), self.muted(look)),
            base,
        ];
        if let Some(kind) = card.kind {
            spans.push(span(format!("{SEPARATOR}{kind}"), self.muted(look)));
        }
        spans
    }

    fn progress(&self, card: &PullCard<'_>, look: BlockRow) -> Vec<Span> {
        let fg = |role| self.theme.plugin_fg(role);
        let mut spans = Vec::new();
        if let Some(steps) = card.steps {
            let s = if steps == 1 { "" } else { "s" };
            let text = format!("explained{SEPARATOR}{steps} step{s}    ");
            spans.push(span(text, fg(PluginRole::Ok)));
        }
        let PullProgress::Opened {
            good,
            bad,
            left,
            has_new_commits,
        } = card.reading
        else {
            spans.push(span("not opened yet", self.muted(look)));
            return spans;
        };
        spans.extend([
            span("reading: ", self.muted(look)),
            span(format!("{ACCEPTED_GLYPH}{good} "), fg(PluginRole::Ok)),
            span(format!("{REJECTED_GLYPH}{bad} "), fg(PluginRole::Error)),
            span(format!("{PENDING_GLYPH}{left}"), fg(PluginRole::Warn)),
        ]);
        if has_new_commits {
            spans.push(bold("  new commits", fg(PluginRole::Info)));
        }
        spans
    }
}

fn span(text: impl Into<String>, fg: Color) -> Span {
    (text.into(), fg, CellModifiers::NONE)
}

fn bold(text: impl Into<String>, fg: Color) -> Span {
    (text.into(), fg, CellModifiers::BOLD)
}

/// Draws `view` in `area`.
pub fn render_pull_list(view: &PullListView<'_>, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    if area.width == 0 {
        return;
    }
    clear(grid, area, theme);
    let mut page = Page { grid, area, theme };
    let plain = BlockRow::plain(theme.bg);
    let all = (0, area.width);
    let heading = [bold(view.heading.as_str(), theme.fg)];
    page.put(area.row, all, &heading, plain);
    for (i, row, from, _) in place_filters(view, area) {
        if row < area.row + area.height {
            let (name, is_used) = &view.filters[i];
            render_pill(page.grid, (row, from), name, *is_used, theme);
        }
    }
    let numbers = view.cards.iter().map(|card| card.number.to_string().len());
    let text = NUMBER_INSET + columns(1 + numbers.max().unwrap_or(0) + GAP);
    let mut next = area.row + HEADER_ROWS;
    for (i, row) in place_cards(view, area) {
        page.card(&view.cards[i], row, text, i == view.selected);
        next = row + CARD_STEP;
    }
    if let Some(words) = &view.words {
        let words = [span(words.as_ref(), theme.fg)];
        page.put(next, (NUMBER_INSET, area.width), &words, plain);
        next += CARD_ROWS - 1;
    }
    let below = view
        .cards
        .len()
        .saturating_sub(view.first + cards_that_fit(area));
    let more = (below > 0).then(|| format!("{below} more below"));
    let note = Some(&view.note).filter(|note| !note.is_empty()).cloned();
    let said: Vec<String> = more.into_iter().chain(note).collect();
    let said = [span(said.join(SEPARATOR), page.muted(plain))];
    page.put(next, (NUMBER_INSET, area.width), &said, plain);
}

/// What of `view`, drawn in `area`, is at the column and row `at`.
#[must_use]
pub fn hit_test_pull_list(
    view: &PullListView<'_>,
    area: Rect,
    (col, row): (u16, u16),
) -> Option<PullListHit> {
    let inside = (area.row..area.row + area.height).contains(&row)
        && (area.col..area.col + area.width).contains(&col);
    if !inside {
        return None;
    }
    let mut filters = place_filters(view, area).into_iter();
    let filter = filters.find(|(_, at, from, to)| *at == row && (*from..*to).contains(&col));
    if let Some((i, ..)) = filter {
        return Some(PullListHit::Filter(i));
    }
    place_cards(view, area)
        .find(|(_, first)| (*first..first + CARD_ROWS).contains(&row))
        .map(|(i, _)| PullListHit::Card(i))
}

#[cfg(test)]
#[path = "pull_list_tests.rs"]
mod tests;
