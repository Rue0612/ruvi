//! The one-line text field of the file tree's prompts and filter, scrolled
//! sideways to keep the cursor in sight.

use ruvi_core::display_map::grapheme_display_width;
use ruvi_tui::ui::{CellGrid, CellModifiers, Color, CursorShape, UiTheme, sanitize_text};

use super::{display_width, next_grapheme, write_sanitized_graphemes};

/// Overflow ellipsis for horizontally scrolled prompt input.
const SCROLL_ELLIPSIS: &str = "…";

struct PromptWindow {
    visible: String,
    has_left: bool,
    has_right: bool,
    cursor_col: usize,
}

fn collect_graphemes<'a>(s: &'a str, out: &mut Vec<(&'a str, usize)>) {
    let mut rest = s;
    while let Some((g, next)) = next_grapheme(rest) {
        rest = next;
        let w = grapheme_display_width(g, 0, 8);
        if w > 0 {
            out.push((g, w));
        }
    }
}

fn visible_prompt_window(
    prefix: &str,
    input: &str,
    cursor_byte: usize,
    inner_cols: usize,
) -> PromptWindow {
    let split = cursor_byte.min(input.len());
    let clean_before = sanitize_text(&input[..split]);
    let clean_after = sanitize_text(&input[split..]);
    let mut graphemes = Vec::new();
    collect_graphemes(clean_before.as_ref(), &mut graphemes);
    let cursor_idx = graphemes.len();
    collect_graphemes(clean_after.as_ref(), &mut graphemes);

    let prefix_w = display_width(prefix);
    let avail = inner_cols.saturating_sub(prefix_w);
    let total_w: usize = graphemes.iter().map(|(_, w)| *w).sum();
    let max_cursor_col = inner_cols.saturating_sub(1);

    if avail == 0 {
        return PromptWindow {
            visible: String::new(),
            has_left: false,
            has_right: false,
            cursor_col: max_cursor_col,
        };
    }

    let len = graphemes.len();
    let fits_without_scroll = total_w < avail || (total_w == avail && cursor_idx < len);
    let (start, end) = if fits_without_scroll {
        (0, len)
    } else {
        let before_w: usize = graphemes[..cursor_idx].iter().map(|(_, w)| *w).sum();
        let cur_w = graphemes.get(cursor_idx).map_or(1, |(_, w)| *w);
        if before_w + cur_w < avail {
            let mut end = 0;
            let mut used = 0;
            while end < len && used + graphemes[end].1 < avail {
                used += graphemes[end].1;
                end += 1;
            }
            (0, end)
        } else {
            let tail_budget = avail
                .saturating_sub(1)
                .saturating_sub(usize::from(cursor_idx == len && avail > 1));
            let mut tail_start = len;
            let mut used = 0;
            while tail_start > 0 && used + graphemes[tail_start - 1].1 <= tail_budget {
                tail_start -= 1;
                used += graphemes[tail_start].1;
            }
            if tail_start <= cursor_idx {
                (tail_start, len)
            } else {
                let budget = avail.saturating_sub(2);
                let mut s = cursor_idx;
                let mut e = cursor_idx;
                let mut used = 0;
                if e < len && graphemes[e].1 <= budget {
                    used += graphemes[e].1;
                    e += 1;
                }
                let left_target = budget / 2;
                while s > 0 && used + graphemes[s - 1].1 <= budget && used < left_target {
                    s -= 1;
                    used += graphemes[s].1;
                }
                while e < len && used + graphemes[e].1 <= budget {
                    used += graphemes[e].1;
                    e += 1;
                }
                while s > 0 && used + graphemes[s - 1].1 <= budget {
                    s -= 1;
                    used += graphemes[s].1;
                }
                (s, e)
            }
        }
    };

    let has_left = start > 0;
    let has_right = end < len;
    let visible: String = graphemes[start..end].iter().map(|(g, _)| *g).collect();
    let before_cursor_w: usize = graphemes[start..cursor_idx.clamp(start, end)]
        .iter()
        .map(|(_, w)| *w)
        .sum();
    let cursor_col = prefix_w
        .saturating_add(usize::from(has_left))
        .saturating_add(before_cursor_w)
        .min(max_cursor_col);

    PromptWindow {
        visible,
        has_left,
        has_right,
        cursor_col,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "prompt row writer takes grid, theme, coordinates, budget, and active prompt parts"
)]
pub(super) fn render_text_prompt_row(
    grid: &mut CellGrid,
    theme: &UiTheme,
    row: u16,
    start_col: u16,
    inner_cols: usize,
    prefix: &str,
    input: &str,
    cursor: usize,
    bg: Color,
) {
    let win = visible_prompt_window(prefix, input, cursor, inner_cols);
    let mut off = write_sanitized_graphemes(
        grid,
        row,
        start_col,
        0,
        inner_cols,
        prefix,
        theme.cmdline_fg,
        bg,
        CellModifiers::NONE,
    );
    if win.has_left {
        off = write_sanitized_graphemes(
            grid,
            row,
            start_col,
            off,
            inner_cols,
            SCROLL_ELLIPSIS,
            theme.gutter_fg,
            bg,
            CellModifiers::NONE,
        );
    }
    off = write_sanitized_graphemes(
        grid,
        row,
        start_col,
        off,
        inner_cols,
        &win.visible,
        theme.cmdline_fg,
        bg,
        CellModifiers::NONE,
    );
    if win.has_right {
        let _ = write_sanitized_graphemes(
            grid,
            row,
            start_col,
            off,
            inner_cols,
            SCROLL_ELLIPSIS,
            theme.gutter_fg,
            bg,
            CellModifiers::NONE,
        );
    }
    let cursor_col = start_col.saturating_add(u16::try_from(win.cursor_col).unwrap_or(0));
    grid.set_cursor(Some((row, cursor_col)), CursorShape::Bar);
}
