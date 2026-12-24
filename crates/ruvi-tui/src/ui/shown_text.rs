//! One line of text the user or a plugin wrote, cell by cell, with the codes
//! of invisible characters in the error colors (decision 0037).

use std::borrow::Cow;

use ruvi_core::visible_text::visible_grapheme;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::UiTheme;
use crate::ui::grid::Color;
use crate::ui::render::invisible_colors;

/// `grapheme` as drawn and its colors: `colors`, or the error colors when
/// it is a code.
pub(crate) fn shown_cells<'a>(
    grapheme: &'a str,
    colors: (Color, Color),
    theme: &UiTheme,
) -> (Cow<'a, str>, (Color, Color)) {
    let shown = visible_grapheme(grapheme);
    let colors = match shown {
        Cow::Borrowed(_) => colors,
        Cow::Owned(_) => invisible_colors(theme),
    };
    (shown, colors)
}

/// The cells of `shown`, one by one, with the column each starts at.
pub(crate) fn cells(shown: &str) -> impl Iterator<Item = (usize, &str, usize)> {
    shown.graphemes(true).scan(0, |used, piece| {
        let at = *used;
        *used += piece.width();
        Some((at, piece, piece.width()))
    })
}
