//! What a `:s` that is being typed will do: a strip over the command line
//! with the first lines it changes, the letters it takes, and a statusline
//! that says what becomes what. It is a part of the editor's screen, not a
//! box over it, so it has no bar and keeps the columns of the file.

use ruvi_core::editor::{
    SubstitutePreviewRow, SubstitutePreviewSnapshot, SubstituteReplacementSpan, TypedSubstitute,
};

use super::*;
use crate::ui::file_text::{CHARS_PER_COL, fill_file_text, line_pieces, put_line};
use crate::ui::overlays::{ELLIPSIS, Span, put_spans, width};
use crate::ui::pending_badge::draw_pending_badge;

/// Most changed lines shown.
const MAX_LINES: usize = 2;
/// Blank columns at the right end.
const RIGHT_PAD: u16 = 2;
/// Fewest columns a line keeps to the right of its first change.
const AFTER_CHANGE: usize = 24;
/// Columns shown before the change of a line whose start is cut off.
const BEFORE_CHANGE: usize = 13;
/// How far quiet text is from the background to the text, in thousandths:
/// enough for a contrast of 4.5:1 in the built-in themes.
const QUIET_PERMILLE: u16 = 680;
const TITLE: &str = "Preview";
const RULE: &str = "─";
/// Before a letter that is on, so that not only its color says so.
const ON: &str = "✓ ";
const OPTIONS_GAP: &str = "   ";
/// Between the text looked for and the new one.
const BECOMES: &str = "  →  ";
/// Fewest common characters worth leaving out of two long texts.
const MIN_COMMON: usize = 5;

/// Text that is less important, but still easy to read.
pub(super) fn quiet(theme: &UiTheme) -> Color {
    mix(theme.float_bg, theme.float_fg, QUIET_PERMILLE)
}

/// The columns of the strip.
struct Columns {
    /// Where the line numbers end.
    number_end: u16,
    /// Where the code starts, and the title with it.
    code: u16,
    /// Columns for the code.
    room: usize,
}

impl Columns {
    /// Those of the file in `pane`, unless too little is left right of them.
    fn of(pane: &PaneView<'_>, screen: u16) -> Self {
        let options = WindowOptions {
            number: true,
            ..pane.options.clone()
        };
        let (signs, numbers, folds) = gutter_parts(line_count(pane.rope), &options);
        let gutter = signs + numbers + folds;
        let left = if pane.rect.col > screen / 2 {
            0
        } else {
            pane.rect.col
        };
        let code = left + gutter;
        Self {
            number_end: code - folds - 1,
            code,
            room: usize::from(screen.saturating_sub(code + 1)),
        }
    }
}

/// Draws the strip whose last row is right above `cmd_row`.
pub(super) fn render_substitute_preview(
    snapshot: &RenderSnapshot,
    pane: &PaneView<'_>,
    grid: &mut CellGrid,
    cmd_row: u16,
    theme: &UiTheme,
) {
    let Some(preview) = &snapshot.substitute_preview else {
        return;
    };
    let Some(status_row) = cmd_row.checked_sub(1) else {
        return;
    };
    let columns = Columns::of(pane, grid.width());
    let tabstop = usize::from(pane.options.tabstop);
    if !preview.command.find.is_empty() {
        render_change(&preview.command, snapshot, pane, grid, status_row, theme);
    }

    // The file keeps a row at least.
    let room = status_row.saturating_sub(1);
    if room == 0 || columns.room == 0 {
        return;
    }
    let options = u16::from(preview.command.hints && room > 1);
    let blank = u16::from(!preview.lines.is_empty() && room > 2 + options);
    let lines = usize::from(room - 1 - options - blank).min(MAX_LINES);
    let lines = &preview.lines[..lines.min(preview.lines.len())];
    let height = 1 + u16::try_from(lines.len()).unwrap_or(0) + blank + options;
    let area = Rect {
        row: status_row - height,
        col: 0,
        width: grid.width(),
        height,
    };
    fill_file_text(grid, area, theme);
    render_title(preview, grid, area.row, &columns, theme);
    for (row, line) in (area.row + 1..).zip(lines) {
        let shown = (line, preview.command.replaces);
        render_line(grid, row, shown, &columns, tabstop, theme);
    }
    if options > 0 {
        render_options(&preview.command, grid, status_row - 1, &columns, theme);
    }
}

/// The title and the totals, in a line that parts the strip from the file.
fn render_title(
    preview: &SubstitutePreviewSnapshot,
    grid: &mut CellGrid,
    row: u16,
    columns: &Columns,
    theme: &UiTheme,
) {
    let (bg, end) = (theme.float_bg, grid.width());
    for col in 0..end {
        let fg = theme.gutter_fg;
        grid.set_cell(row, col, RULE, fg, bg, None, CellModifiers::NONE);
    }
    let title = [(format!(" {TITLE} "), theme.float_fg, CellModifiers::BOLD)];
    put_spans(grid, row, columns.code - 1, &title, columns.room, bg);
    if !preview.command.counted {
        return;
    }
    let more = if preview.more { "+" } else { "" };
    let count = |n: usize, one: &str, many: &str| {
        let word = if n == 1 && !preview.more { one } else { many };
        format!("{n}{more} {word}")
    };
    let matches = count(preview.total_matches, "match", "matches");
    let lines = count(preview.affected_lines, "line", "lines");
    let from = usize::from(columns.code) + width(TITLE) + 1;
    let room = usize::from(end - RIGHT_PAD.min(end)) + 1;
    let texts = [format!(" {matches}, {lines} "), format!(" {matches} ")];
    let fits = |text: &String| from + width(text) <= room;
    if let Some(text) = texts.into_iter().find(fits) {
        let col = u16::try_from(room - width(&text)).unwrap_or(end);
        let span = [(text, quiet(theme), CellModifiers::NONE)];
        put_spans(grid, row, col, &span, usize::from(end), bg);
    }
}

/// One changed line under its number. A long one starts shortly before its
/// first change.
fn render_line(
    grid: &mut CellGrid,
    row: u16,
    (line, replaces): (&SubstitutePreviewRow, bool),
    columns: &Columns,
    tabstop: usize,
    theme: &UiTheme,
) {
    let bg = theme.float_bg;
    let number = (line.row.0 + 1).to_string();
    let col = usize::from(columns.number_end).saturating_sub(width(&number));
    let number = [(number, quiet(theme), CellModifiers::NONE)];
    let at = u16::try_from(col).unwrap_or(0);
    put_spans(grid, row, at, &number, usize::from(columns.code), bg);

    let start = first_shown(line, columns.room);
    let (mut col, mut room) = (columns.code, columns.room);
    if start > 0 {
        grid.set_cell(
            row,
            col,
            ELLIPSIS,
            quiet(theme),
            bg,
            None,
            CellModifiers::NONE,
        );
        (col, room) = (col + 1, room - 1);
    }
    let rest = &line.after[start..];
    let most = (room + 1).saturating_mul(CHARS_PER_COL);
    let end = rest
        .char_indices()
        .nth(most)
        .map_or(rest.len(), |(at, _)| at);
    let head = (&rest[..end], end == rest.len());
    let mut shown = line_pieces(head, start, (&line.syntax, tabstop), room, bg, theme);
    let mut matches = MatchColors::new(theme);
    for piece in &mut shown.pieces {
        if !in_replacement(&line.replacements, piece.byte) {
            continue;
        }
        (piece.colors, piece.modifiers) = if replaces {
            (
                (theme.float_bg, theme.git.added),
                CellModifiers::BOLD | CellModifiers::MARKED,
            )
        } else {
            let (letter, block, marks) = matches.of(false, piece.colors.0);
            ((letter, block), marks)
        };
    }
    put_line(grid, (row, col), shown, room, bg, theme);
}

/// Returns whether `byte` lies inside any sorted, non-overlapping replacement span.
fn in_replacement(replacements: &[SubstituteReplacementSpan], byte: usize) -> bool {
    let idx = replacements.partition_point(|span| span.after_end <= byte);
    replacements
        .get(idx)
        .is_some_and(|span| span.after_start <= byte && byte < span.after_end)
}

/// Where to start `line` so that its first change shows in `room` columns.
fn first_shown(line: &SubstitutePreviewRow, room: usize) -> usize {
    let change = line.replacements.first().map_or(0, |span| span.after_start);
    let before = &line.after[..change];
    if width(before) <= room.saturating_sub(AFTER_CHANGE) {
        return 0;
    }
    let mut used = 0;
    let mut start = change;
    for (at, grapheme) in before.grapheme_indices(true).rev() {
        used += width(grapheme).max(1);
        if used > BEFORE_CHANGE {
            break;
        }
        start = at;
    }
    start
}

/// The letters the command takes, and which of them are on. Without room for
/// the words only the letters show.
fn render_options(
    command: &TypedSubstitute,
    grid: &mut CellGrid,
    row: u16,
    columns: &Columns,
    theme: &UiTheme,
) {
    let options = [
        ("%", "whole file", command.whole_file),
        ("g", "every match", command.every_match),
        ("c", "ask first", command.ask_first),
        ("i", "any case", command.any_case),
    ];
    let spans = |words: bool| {
        let mut spans: Vec<Span> = Vec::new();
        for (letter, does, on) in options {
            let (key_fg, fg, weight, mark) = if on {
                let key = theme.dialog_key_fg;
                (key, theme.float_fg, CellModifiers::BOLD, ON.to_owned())
            } else {
                let fg = quiet(theme);
                (fg, fg, CellModifiers::NONE, " ".repeat(width(ON)))
            };
            spans.push((mark, fg, weight));
            spans.push((letter.to_owned(), key_fg, weight));
            if words {
                spans.push((format!(" {does}"), fg, weight));
            }
            spans.push((OPTIONS_GAP.to_owned(), fg, CellModifiers::NONE));
        }
        spans.pop();
        spans
    };
    // The letters are in line with the code, so their marks are before it.
    let marks = u16::try_from(width(ON)).unwrap_or(0);
    let room = columns.room + usize::from(marks);
    let long = spans(true);
    let wide: usize = long.iter().map(|span| width(&span.0)).sum();
    let shown = if wide <= room { long } else { spans(false) };
    let col = columns.code.saturating_sub(marks);
    put_spans(grid, row, col, &shown, room, theme.float_bg);
}

/// The statusline across the screen, with what becomes what in place of the
/// file's name.
fn render_change(
    command: &TypedSubstitute,
    snapshot: &RenderSnapshot,
    pane: &PaneView<'_>,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) {
    let find = sanitize_text(&command.find).into_owned();
    let with = command
        .with
        .as_deref()
        .map(|with| sanitize_text(with).into_owned());
    let whole = match &with {
        Some(with) => format!("{find}{BECOMES}{with}"),
        None => find.clone(),
    };
    let pane = PaneView {
        active: true,
        instead_of_name: Some(&whole),
        ..*pane
    };
    let pending = snapshot.statusline.pending;
    let end = draw_pending_badge(pending, grid, row, (0, grid.width()), theme);
    let name = render_statusline(&pane, snapshot, grid, row, 0, end, theme);

    let (fg, bg) = (theme.statusline_fg, theme.statusline_bg);
    for col in name.clone() {
        grid.set_cell_with_char(row, col, ' ', fg, bg, None, CellModifiers::NONE);
    }
    let room = usize::from(name.end.saturating_sub(name.start)).saturating_sub(2);
    let (find, with) = fit(&find, with.as_deref(), room);
    let mut spans = vec![(find, fg, CellModifiers::BOLD)];
    if let Some(with) = with {
        let arrow = mix(bg, fg, QUIET_PERMILLE);
        spans.push((BECOMES.to_owned(), arrow, CellModifiers::NONE));
        spans.push((with, fg, CellModifiers::BOLD));
    }
    put_spans(grid, row, name.start.saturating_add(1), &spans, room, bg);
}

/// Both texts cut so that they fit in `room` columns with the arrow. Two long
/// ones that start alike leave that part out, since it doesn't change.
fn fit(find: &str, with: Option<&str>, room: usize) -> (String, Option<String>) {
    let Some(with) = with else {
        return (cut(find, room), None);
    };
    let room = room.saturating_sub(width(BECOMES));
    if width(find) + width(with) <= room {
        return (find.to_owned(), Some(with.to_owned()));
    }
    let same = find.graphemes(true).zip(with.graphemes(true));
    let same: Vec<usize> = same
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .collect();
    let (mut find, mut with) = (Cow::Borrowed(find), Cow::Borrowed(with));
    if let Some((_, left_out)) = same.split_last().filter(|_| same.len() >= MIN_COMMON) {
        let from: usize = left_out.iter().sum();
        find = format!("{ELLIPSIS}{}", &find[from..]).into();
        with = format!("{ELLIPSIS}{}", &with[from..]).into();
    }
    // A short one leaves the rest of its half to the other.
    let half = room / 2;
    let find_room = half.max(room.saturating_sub(width(&with)));
    let find = cut(&find, find_room);
    let with = cut(&with, room.saturating_sub(width(&find)));
    (find, Some(with))
}

/// `text`, with an ellipsis at its end when it is wider than `room`.
fn cut(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.to_owned();
    }
    let mut kept = String::new();
    for grapheme in text.graphemes(true) {
        if width(&kept) + width(grapheme) + width(ELLIPSIS) > room {
            break;
        }
        kept.push_str(grapheme);
    }
    kept + ELLIPSIS
}

#[cfg(test)]
#[path = "substitute_preview_tests.rs"]
mod tests;
