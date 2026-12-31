//! What a list shows about the line its cursor is on ([`ViewDetail`], decision
//! 0120): under the list, and drawn again as the cursor moves. The plugin
//! sends all of them at once, so it never hears where the cursor is.

use ruvi_protocols::plugin::{Span, View, ViewDetail};
use ruvi_tui::ui::{BlockRow, CellGrid, PluginRole, UiTheme};

use super::super::views::can_stop;
use super::{Layout, Look, Shown, put_span, put_text, wrap_line};

/// One column of the line between the list and what is under it.
const RULE: &str = "\u{2500}";
/// Ends a detail that is longer than its room.
const MORE: &str = "\u{2026}";

/// How many lines the details of `view` have.
pub(in crate::external_plugins) fn lines_of(view: &View) -> usize {
    view.details.iter().map(|detail| detail.lines.len()).sum()
}

/// Checks the details of `view`: each is about a choice of its list, and no
/// two about the same one.
pub(in crate::external_plugins) fn check(view: &View) -> Result<(), String> {
    let mut last = None;
    for &ViewDetail { line, .. } in &view.details {
        if !can_stop(view, line) {
            return Err(format!(
                "`details` has line {line}, which is not a choice of the list"
            ));
        }
        if last.is_some_and(|last| line <= last) {
            return Err("`details` must have their lines in rising order".to_owned());
        }
        last = Some(line);
    }
    Ok(())
}

/// Draws the line under the list, and what `shown` has about the line its
/// cursor is on.
pub(super) fn draw(shown: Shown<'_>, layout: &Layout, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(area) = layout.detail else {
        return;
    };
    let cols = usize::from(area.width);
    let muted = theme.plugin_fg(PluginRole::Muted);
    let rule = area.row - layout.above_detail().div_ceil(2);
    put_text(
        grid,
        (rule, area.col),
        cols,
        &RULE.repeat(cols),
        muted,
        theme,
    );

    let details = &shown.view.details;
    let Ok(at) = details.binary_search_by_key(&shown.cursor, |detail| detail.line) else {
        return;
    };
    let lines = details[at].lines.iter();
    let rows: Vec<_> = lines.flat_map(|line| wrap_line(line, cols)).collect();
    let room = usize::from(area.height);
    let cut = rows.len() > room;
    if cut && room == 1 {
        if cols == 0 {
            return;
        }
        let off = if cols > 1 {
            draw_segments(grid, (area.row, area.col), cols - 1, &rows[0], theme)
        } else {
            0
        };
        let col = area
            .col
            .saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
        put_text(grid, (area.row, col), cols - off, MORE, muted, theme);
        return;
    }
    let fits = if cut { room - 1 } else { room };
    for (row, segments) in (area.row..).zip(rows.iter().take(fits)) {
        draw_segments(grid, (row, area.col), cols, segments, theme);
    }
    if cut {
        let last = area.row + area.height - 1;
        put_text(grid, (last, area.col), cols, MORE, muted, theme);
    }
}

/// Draws styled `segments` at `at` within `max_cols` columns, returning the
/// columns written.
fn draw_segments(
    grid: &mut CellGrid,
    at: (u16, u16),
    max_cols: usize,
    segments: &[(
        String,
        (
            ruvi_protocols::plugin::Style,
            Option<ruvi_protocols::plugin::Style>,
        ),
    )],
    theme: &UiTheme,
) -> usize {
    let back = theme.block_bg();
    let mut off = 0;
    for (text, (style, bg)) in segments {
        let span = Span {
            text: text.clone(),
            style: *style,
            bg: *bg,
        };
        off = put_span(
            grid,
            at,
            off,
            max_cols,
            &span,
            BlockRow::plain(back),
            Look::Plain,
            theme,
        );
    }
    off
}

#[cfg(test)]
#[path = "views_details_tests.rs"]
mod tests;
