//! What a tab input's plugin says about it (`ui/input/status`), in the
//! statusline over the input: the mode the next message is sent in, for
//! example.

use ruvi_protocols::plugin::Span;
use ruvi_tui::ui::{CellGrid, CellModifiers, CellStyle, UiTheme};

use super::home::home_color;
use super::view_style::span_modifiers;

/// Between the name of the tab and the status.
const SEPARATOR: &str = " · ";

/// Draws `status` on `row`, after the last text that ends before column
/// `end`. A statusline with no room for any of it stays as it was.
pub(crate) fn render(status: &[Span], row: u16, end: u16, grid: &mut CellGrid, theme: &UiTheme) {
    let written = |col: u16| {
        grid.get(row, col)
            .is_some_and(|c| c.is_continuation || grid.resolve_grapheme(&c.grapheme) != " ")
    };
    let Some(last) = (0..end).rev().find(|col| written(*col)) else {
        return;
    };
    let start = last + 1;
    let max = usize::from(end - start);
    if status.is_empty() || max <= SEPARATOR.chars().count() {
        return;
    }
    let mut used = 0;
    let mut put = |text: &str, fg, modifiers| {
        let col = start.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
        let style = CellStyle::new(fg, theme.statusline_bg, modifiers);
        used += grid.write_text(row, col, max.saturating_sub(used), text, style);
    };
    put(SEPARATOR, theme.statusline_fg, CellModifiers::NONE);
    for span in status {
        put(
            &span.text,
            home_color(span.style, theme),
            span_modifiers(span.style),
        );
    }
}

#[cfg(test)]
mod tests {
    use ruvi_protocols::plugin::Style;

    use super::*;

    fn draw(status: &str, end: u16) -> String {
        let theme = UiTheme::default();
        let mut grid = CellGrid::new(24, 1);
        for (col, ch) in (0..).zip(" I  Chat a-1".chars()) {
            grid.set_cell_with_char(0, col, ch, theme.fg, theme.bg, None, CellModifiers::NONE);
        }
        let span = Span {
            text: status.to_owned(),
            style: Style::Warn,
            bg: None,
        };
        render(&[span], 0, end, &mut grid, &theme);
        grid.row_text(0).trim_end().to_owned()
    }

    #[test]
    fn it_follows_the_name_of_the_tab() {
        assert_eq!(draw("Plan", 24), " I  Chat a-1 · Plan");
    }

    #[test]
    fn a_narrow_statusline_cuts_it_or_leaves_it_out() {
        assert_eq!(draw("Plan", 17), " I  Chat a-1 · Pl");
        assert_eq!(draw("Plan", 15), " I  Chat a-1");
    }

    #[test]
    fn control_characters_never_reach_the_screen() {
        assert!(!draw("\u{1b}[2J", 24).contains('\u{1b}'));
    }
}
