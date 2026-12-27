//! The review bar: one row under the windows of a review tab (decision
//! 0031) with the review's title, the file shown, the hunk under the cursor
//! and the decisions so far. The diff itself is drawn by the editor windows.
//!
//! Colors come only from [`UiTheme`] (Rule 4).

use crate::ui::PluginRole;
use ruvi_core::layout::Rect;
use ruvi_core::review::{HunkDecision, ReviewLayout, ReviewSnapshot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

const LEAD: &str = " Review: ";
const SEPARATOR: &str = " │ ";
const ACCEPTED_GLYPH: &str = "✓";
const REJECTED_GLYPH: &str = "✗";
const PENDING_GLYPH: &str = "·";
const NOTE_PREFIX: &str = "ℹ ";
const RECOMMENDED_SUFFIX: &str = " (recommended)";
const REASON_PREFIX: &str = ": ";
/// Follows the path of a file that the review deletes.
pub const DELETED_SUFFIX: &str = " (deleted)";
const ELLIPSIS: &str = "…";

/// Words for the view on screen.
const fn layout_words(layout: ReviewLayout) -> &'static str {
    match layout {
        ReviewLayout::SideBySide => "side by side",
        ReviewLayout::Inline => "inline",
    }
}

/// Words for the decision on the hunk under the cursor.
const fn decision_word(decision: HunkDecision) -> &'static str {
    match decision {
        HunkDecision::Accepted => "accepted",
        HunkDecision::Rejected => "rejected",
        HunkDecision::Pending => "pending",
    }
}

const fn decision_fg(decision: HunkDecision, theme: &UiTheme) -> Color {
    match decision {
        HunkDecision::Accepted => theme.plugin_fg(PluginRole::Ok),
        HunkDecision::Rejected => theme.plugin_fg(PluginRole::Error),
        HunkDecision::Pending => theme.plugin_fg(PluginRole::Warn),
    }
}

/// Draws the bar of `snapshot` in the first row of `area`.
pub fn render_review_bar(
    snapshot: &ReviewSnapshot,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let mut pen = Pen::new(grid, area, theme.statusline_bg);
    let (fg, muted) = (theme.statusline_fg, theme.plugin_fg(PluginRole::Muted));
    pen.put(
        LEAD,
        theme.plugin_fg(PluginRole::Accent),
        CellModifiers::BOLD,
    );
    pen.put(&sanitize_text(&snapshot.title), fg, CellModifiers::BOLD);
    if let Some(file) = snapshot.files.get(snapshot.active_file) {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        let path = file.path.display().to_string();
        pen.put(&sanitize_text(&path), fg, CellModifiers::NONE);
        if file.deletes {
            let color = theme.plugin_fg(PluginRole::Error);
            pen.put(DELETED_SUFFIX, color, CellModifiers::NONE);
        }
        let position = format!(" ({}/{})", snapshot.active_file + 1, snapshot.files.len());
        pen.put(&position, muted, CellModifiers::NONE);
        let (accepted, rejected, pending) = file.counts;
        if let Some(decision) = snapshot.active_decision {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
            let total = accepted + rejected + pending;
            let hunk = format!("hunk {}/{total} ", snapshot.active_hunk + 1);
            pen.put(&hunk, fg, CellModifiers::NONE);
            let decision_color = decision_fg(decision, theme);
            pen.put(decision_word(decision), decision_color, CellModifiers::BOLD);
            if let Some(reason) = &snapshot.active_reason {
                pen.put(REASON_PREFIX, muted, CellModifiers::NONE);
                pen.put(&sanitize_text(reason), fg, CellModifiers::NONE);
            }
        }
    }
    let counts = snapshot.files.iter().fold((0, 0, 0), |acc, f| {
        (acc.0 + f.counts.0, acc.1 + f.counts.1, acc.2 + f.counts.2)
    });
    put_counts(&mut pen, counts, theme);
    pen.put(SEPARATOR, muted, CellModifiers::NONE);
    pen.put(layout_words(snapshot.layout), fg, CellModifiers::NONE);
    if snapshot.recommended {
        pen.put(RECOMMENDED_SUFFIX, muted, CellModifiers::NONE);
    }
    if let Some(note) = &snapshot.note {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        pen.put(
            NOTE_PREFIX,
            theme.plugin_fg(PluginRole::Info),
            CellModifiers::BOLD,
        );
        pen.put(&sanitize_text(note), fg, CellModifiers::NONE);
    }
}

/// Writes how many changes were accepted, rejected and not answered.
fn put_counts(
    pen: &mut Pen<'_>,
    (accepted, rejected, pending): (usize, usize, usize),
    theme: &UiTheme,
) {
    let muted = theme.plugin_fg(PluginRole::Muted);
    pen.put(SEPARATOR, muted, CellModifiers::NONE);
    let ok = theme.plugin_fg(PluginRole::Ok);
    pen.put(
        &format!("{ACCEPTED_GLYPH}{accepted} "),
        ok,
        CellModifiers::NONE,
    );
    let bad = theme.plugin_fg(PluginRole::Error);
    pen.put(
        &format!("{REJECTED_GLYPH}{rejected} "),
        bad,
        CellModifiers::NONE,
    );
    pen.put(
        &format!("{PENDING_GLYPH}{pending}"),
        muted,
        CellModifiers::NONE,
    );
}

const MAP_LEAD: &str = " Map: ";
const BROWSING_WORD: &str = "browsing";
const EDITING_WORD: &str = "editing";

/// What the bar under a review's map, or the code in its place, shows.
#[derive(Clone, Copy, Debug)]
pub struct MapCodeBar<'a> {
    /// The node's title.
    pub node: &'a str,
    /// The node's file while its code shows, and whether the window shows
    /// the proposal to edit it, else the read-only copy to browse the map
    /// from. `None` under the map itself.
    pub file: Option<(&'a str, bool)>,
    /// Changes of the review accepted, rejected and still to answer.
    pub counts: (usize, usize, usize),
    /// The keys that answer the node, and what each does.
    pub keys: &'a [(String, &'a str)],
}

/// Draws the bar under a review's map or a node's code (decisions 0031 and
/// 0061), in the first row of `area`: the node, its file, whether the code
/// is browsed or edited, the answers so far and the keys of the next step.
pub fn render_map_code_bar(bar: MapCodeBar<'_>, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let mut pen = Pen::new(grid, area, theme.statusline_bg);
    let (fg, muted) = (theme.statusline_fg, theme.plugin_fg(PluginRole::Muted));
    pen.put(
        MAP_LEAD,
        theme.plugin_fg(PluginRole::Accent),
        CellModifiers::BOLD,
    );
    pen.put(&sanitize_text(bar.node), fg, CellModifiers::BOLD);
    if let Some((path, editing)) = bar.file {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        pen.put(&sanitize_text(path), fg, CellModifiers::NONE);
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        let (word, color) = if editing {
            (EDITING_WORD, theme.plugin_fg(PluginRole::Warn))
        } else {
            (BROWSING_WORD, theme.plugin_fg(PluginRole::Info))
        };
        pen.put(word, color, CellModifiers::BOLD);
    }
    put_counts(&mut pen, bar.counts, theme);
    if matches!(bar.file, Some((_, true))) {
        return;
    }
    pen.put(SEPARATOR, muted, CellModifiers::NONE);
    for (key, does) in bar.keys {
        pen.put(key, fg, CellModifiers::BOLD);
        pen.put(&format!(" {does}  "), muted, CellModifiers::NONE);
    }
}

/// Writes text left to right in one row, cutting it with `…` at the edge.
struct Pen<'a> {
    grid: &'a mut CellGrid,
    row: u16,
    col: u16,
    end: u16,
    bg: Color,
    full: bool,
}

impl<'a> Pen<'a> {
    fn new(grid: &'a mut CellGrid, area: Rect, bg: Color) -> Self {
        let end = area.col.saturating_add(area.width);
        for col in area.col..end {
            grid.set_cell_with_char(area.row, col, ' ', bg, bg, None, CellModifiers::NONE);
        }
        Self {
            grid,
            row: area.row,
            col: area.col,
            end,
            bg,
            full: false,
        }
    }

    fn put(&mut self, text: &str, fg: Color, modifiers: CellModifiers) {
        for grapheme in text.graphemes(true) {
            if self.full {
                return;
            }
            let width = u16::try_from(grapheme.width()).unwrap_or(u16::MAX);
            if width == 0 {
                continue;
            }
            if self.col.saturating_add(width) >= self.end {
                let last = self.end.saturating_sub(1).max(self.col);
                self.grid
                    .set_cell(self.row, last, ELLIPSIS, fg, self.bg, None, modifiers);
                self.full = true;
                return;
            }
            self.grid
                .set_cell(self.row, self.col, grapheme, fg, self.bg, None, modifiers);
            self.col += width;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ruvi_core::review::{ReviewFileSummary, ReviewLayout};

    use super::*;

    fn snapshot(title: &str) -> ReviewSnapshot {
        ReviewSnapshot {
            id: 1,
            title: title.to_owned(),
            layout: ReviewLayout::SideBySide,
            files: vec![
                ReviewFileSummary {
                    path: PathBuf::from("src/lib.rs"),
                    counts: (1, 0, 1),
                    active: true,
                    deletes: false,
                },
                ReviewFileSummary {
                    path: PathBuf::from("src/main.rs"),
                    counts: (0, 1, 0),
                    active: false,
                    deletes: false,
                },
            ],
            active_file: 0,
            active_hunk: 1,
            active_decision: Some(HunkDecision::Pending),
            recommended: true,
            active_reason: None,
            note: Some("check the error path".to_owned()),
        }
    }

    fn bar(width: u16, rows: u16, title: &str) -> CellGrid {
        let mut grid = CellGrid::new(width, rows);
        let area = Rect {
            row: rows - 1,
            col: 0,
            width,
            height: 1,
        };
        render_review_bar(&snapshot(title), area, &mut grid, &UiTheme::default());
        grid
    }

    #[test]
    fn the_bar_names_the_file_the_hunk_and_the_decisions() {
        let grid = bar(120, 3, "Turn 3");
        let text = grid.row_text(2);
        for part in [
            "Review: Turn 3",
            "src/lib.rs (1/2)",
            "hunk 2/2 pending",
            "✓1 ✗1 ·1 │ side by side (recommended)",
            "ℹ check the error path",
        ] {
            assert!(text.contains(part), "{part:?} in {text:?}");
        }
        assert_eq!(grid.row_text(0).trim(), "");
    }

    #[test]
    fn a_narrow_bar_is_cut_and_control_characters_are_not_drawn() {
        let grid = bar(20, 1, "a\u{1b}[31mb");
        let text = grid.row_text(0);
        assert!(text.trim_end().ends_with(ELLIPSIS), "{text:?}");
        assert!(!text.contains('\u{1b}'), "{text:?}");
    }
}

#[cfg(test)]
mod reason_tests {
    use std::path::PathBuf;

    use ruvi_core::review::{ReviewFileSummary, ReviewLayout};

    use super::*;

    #[test]
    fn a_rejected_hunk_shows_its_reason_in_the_bar() {
        let snapshot = ReviewSnapshot {
            id: 1,
            title: "Turn".to_owned(),
            layout: ReviewLayout::Inline,
            files: vec![ReviewFileSummary {
                path: PathBuf::from("a.rs"),
                counts: (0, 1, 0),
                active: true,
                deletes: false,
            }],
            active_file: 0,
            active_hunk: 0,
            active_decision: Some(HunkDecision::Rejected),
            recommended: false,
            active_reason: Some("breaks the parser".to_owned()),
            note: None,
        };
        let mut grid = CellGrid::new(100, 1);
        let area = Rect {
            row: 0,
            col: 0,
            width: 100,
            height: 1,
        };
        render_review_bar(&snapshot, area, &mut grid, &UiTheme::default());
        let text = grid.row_text(0);
        assert!(
            text.contains("hunk 1/1 rejected: breaks the parser"),
            "{text:?}"
        );
        assert!(text.contains("inline"), "{text:?}");
        assert!(!text.contains("(recommended)"), "{text:?}");
    }

    #[test]
    fn the_map_code_bar_names_the_node_the_file_and_the_mode() {
        let mut grid = CellGrid::new(80, 1);
        let area = Rect {
            row: 0,
            col: 0,
            width: 80,
            height: 1,
        };
        let bar = MapCodeBar {
            node: "Parse the header",
            file: Some(("src/parse.rs", false)),
            counts: (1, 0, 2),
            keys: &[("y".to_owned(), "accept")],
        };
        render_map_code_bar(bar, area, &mut grid, &UiTheme::default());
        let text = grid.row_text(0);
        assert!(
            text.starts_with(
                " Map: Parse the header │ src/parse.rs │ browsing │ ✓1 ✗0 ·2 │ y accept"
            ),
            "{text:?}"
        );
        let editing = MapCodeBar {
            file: Some(("src/parse.rs", true)),
            ..bar
        };
        render_map_code_bar(editing, area, &mut grid, &UiTheme::default());
        assert!(grid.row_text(0).contains("│ editing"));
        let map = MapCodeBar {
            file: None,
            keys: &[("<CR>".to_owned(), "start")],
            ..bar
        };
        render_map_code_bar(map, area, &mut grid, &UiTheme::default());
        let text = grid.row_text(0);
        let expected = " Map: Parse the header │ ✓1 ✗0 ·2 │ <CR> start";
        assert!(text.starts_with(expected), "{text:?}");
    }
}
