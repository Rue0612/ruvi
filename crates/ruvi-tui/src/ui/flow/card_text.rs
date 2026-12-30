//! The texts under and beside the title of a card.

use ruvi_core::flow::map::wrap_text;
use ruvi_core::flow::{FlowCardState, FlowSpan, FlowStyle};
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::CellModifiers;
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_contrast::muted_on;
use super::card_pen::Pen;
use super::cards::text_color;
use super::layers::style_color;

/// One filled cell of a progress bar.
pub(super) const PROGRESS_FILLED: &str = "━";
/// One unfilled cell of a progress bar.
pub(super) const PROGRESS_EMPTY: &str = "─";

/// One line under a title. A bar takes the room the texts after it leave.
pub(super) fn draw_line(pen: &mut Pen<'_>, spans: &[FlowSpan], theme: &UiTheme) {
    for (at, span) in spans.iter().enumerate() {
        let texts = spans[at..].iter().map(|s| sanitize_text(&s.text));
        let after: usize = texts.map(|text| text.as_ref().width()).sum();
        let free = pen.end.saturating_sub(pen.at.0 + after);
        if let Some(progress) = span.progress {
            let filled = progress.filled(free);
            let done = style_color(FlowStyle::Ok, theme);
            pen.write(&PROGRESS_FILLED.repeat(filled), done, CellModifiers::BOLD);
            let left = PROGRESS_EMPTY.repeat(free - filled);
            pen.write(&left, theme.indent_scope_fg, CellModifiers::NONE);
        } else if span.right {
            pen.at.0 += free;
        }
        let color = match span.style {
            FlowStyle::Muted => muted_on(pen.bg, theme),
            style => text_color(style, theme),
        };
        pen.write(&span.text, color, CellModifiers::NONE);
    }
}

/// The title of a card with `first` columns beside its label and status, and
/// `room` in the rows under it. One that doesn't fit goes on in the empty
/// lines at the top of the card.
pub(super) fn title_rows(
    title: &str,
    card: &FlowCardState,
    room: usize,
    first: usize,
) -> Vec<String> {
    let empty = card.lines.iter().take_while(|line| line.is_empty()).count();
    let mut rows = wrap_text(title, first.min(room).max(1));
    if rows.len() < 2 || empty == 0 {
        return vec![title.to_owned()];
    }
    // What the last row can't hold is cut there.
    let last = rows.split_off(empty.min(rows.len() - 1)).join(" ");
    rows.push(last);
    rows
}
