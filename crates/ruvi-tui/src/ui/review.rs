//! The review bar: one row under the windows of a review tab (decision
//! 0031) with the review's title, the file shown, the hunk under the cursor
//! and the decisions so far. The diff itself is drawn by the editor windows.
//!
//! Both bars budget horizontal space via `allocate_horizontal_budget` so
//! narrow viewports preserve operational state (decisions, mode, counts, key
//! hints) while truncating long titles and paths first (WCAG 2.2 SC 1.4.10).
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

#[path = "review_budget.rs"]
mod budget;

use self::budget::{
    KeysMode, ReviewBarText, counts_width, display_width, plan_map_code_bar, truncate_end,
    truncate_start,
};

const LEAD: &str = " Review: ";
const SEPARATOR: &str = " │ ";
const SEP_WIDTH: usize = 3;
pub(super) const ACCEPTED_GLYPH: &str = "✓";
pub(super) const REJECTED_GLYPH: &str = "✗";
pub(super) const PENDING_GLYPH: &str = "·";
const NOTE_PREFIX: &str = "ℹ ";
const NOTE_PREFIX_WIDTH: usize = 2;
const RECOMMENDED_SUFFIX: &str = " (recommended)";
const REASON_PREFIX: &str = ": ";
/// Follows the path of a file that the review deletes.
pub const DELETED_SUFFIX: &str = " (deleted)";
const ELLIPSIS: &str = "…";

const MAP_LEAD: &str = " Map: ";
const BROWSING_WORD: &str = "browsing";
const READING_WORD: &str = "reading";
const EDITING_WORD: &str = "editing";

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
    let text = ReviewBarText::from_snapshot(snapshot);
    let plan = text.plan(usize::from(area.width).saturating_sub(1));
    let mut pen = Pen::new(grid, area, theme.statusline_bg);
    let (fg, muted) = (theme.statusline_fg, theme.plugin_fg(PluginRole::Muted));
    let mut wrote = false;

    if plan.show_lead {
        pen.put(
            LEAD,
            theme.plugin_fg(PluginRole::Accent),
            CellModifiers::BOLD,
        );
        wrote = true;
    }
    if plan.title_cols > 0 {
        pen.put(
            &truncate_end(&text.title, plan.title_cols),
            fg,
            CellModifiers::BOLD,
        );
        wrote = true;
    }
    if plan.path_cols > 0 || plan.show_deleted || plan.show_position {
        if plan.title_cols > 0 {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        if plan.path_cols > 0 {
            pen.put(
                &truncate_start(&text.path, plan.path_cols),
                fg,
                CellModifiers::NONE,
            );
        }
        if plan.show_deleted {
            pen.put(
                DELETED_SUFFIX,
                theme.plugin_fg(PluginRole::Error),
                CellModifiers::NONE,
            );
        }
        if plan.show_position {
            pen.put(&text.position, muted, CellModifiers::NONE);
        }
        wrote = true;
    }
    if plan.show_hunk
        && let Some(decision) = text.decision
    {
        if wrote {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        pen.put(&text.hunk_prefix, fg, CellModifiers::NONE);
        pen.put(
            decision_word(decision),
            decision_fg(decision, theme),
            CellModifiers::BOLD,
        );
        if plan.reason_cols > 0
            && let Some(reason) = &text.reason
        {
            pen.put(REASON_PREFIX, muted, CellModifiers::NONE);
            pen.put(
                &truncate_end(reason, plan.reason_cols),
                fg,
                CellModifiers::NONE,
            );
        }
        wrote = true;
    }
    if plan.show_counts {
        put_counts(&mut pen, text.counts, theme, wrote);
        wrote = true;
    }
    if plan.show_layout {
        if wrote {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        pen.put(text.layout, fg, CellModifiers::NONE);
        if plan.show_recommended {
            pen.put(RECOMMENDED_SUFFIX, muted, CellModifiers::NONE);
        }
        wrote = true;
    }
    if plan.note_cols > 0
        && let Some(note) = &text.note
    {
        if wrote {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        pen.put(
            NOTE_PREFIX,
            theme.plugin_fg(PluginRole::Info),
            CellModifiers::BOLD,
        );
        pen.put(&truncate_end(note, plan.note_cols), fg, CellModifiers::NONE);
    }
}

/// Writes how many changes were accepted, rejected and not answered.
fn put_counts(
    pen: &mut Pen<'_>,
    (accepted, rejected, pending): (usize, usize, usize),
    theme: &UiTheme,
    leading_sep: bool,
) {
    let muted = theme.plugin_fg(PluginRole::Muted);
    if leading_sep {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
    }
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

/// What the user can do with the code that a map shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeMode {
    /// Answer it, from a read-only copy of the proposal.
    Browsing,
    /// Say what they think of it: the change isn't theirs.
    Reading,
    /// Edit the proposal itself.
    Editing,
}

/// What the bar under a review's map, or the code in its place, shows.
#[derive(Clone, Copy, Debug)]
pub struct MapCodeBar<'a> {
    /// The node's title.
    pub node: &'a str,
    /// The node's file while its code shows, and what the user can do there.
    /// `None` under the map itself.
    pub file: Option<(&'a str, CodeMode)>,
    /// Changes of the review accepted, rejected and still to answer.
    pub counts: (usize, usize, usize),
    /// The keys that answer the node, and what each does.
    pub keys: &'a [(String, &'a str)],
}

fn put_keys(pen: &mut Pen<'_>, keys: &[(String, String)], mode: KeysMode, theme: &UiTheme) {
    let key_fg = theme.plugin_fg(PluginRole::Key);
    let muted = theme.plugin_fg(PluginRole::Muted);
    let gap = if mode == KeysMode::DoubleSpace {
        "  "
    } else {
        " "
    };
    for (idx, (key, does)) in keys.iter().enumerate() {
        if idx > 0 {
            pen.put(gap, muted, CellModifiers::NONE);
        }
        pen.put(key, key_fg, CellModifiers::BOLD);
        if mode != KeysMode::KeyOnly {
            pen.put(&format!(" {does}"), muted, CellModifiers::NONE);
        }
    }
}

/// Draws the bar under a review's map or a node's code (decisions 0031 and
/// 0061), in the first row of `area`: the node, its file, whether the code
/// is browsed or edited, the answers so far and the keys of the next step.
pub fn render_map_code_bar(bar: MapCodeBar<'_>, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let node = sanitize_text(bar.node).into_owned();
    let file = bar
        .file
        .map(|(p, mode)| (sanitize_text(p).into_owned(), mode));
    let editing = file.as_ref().is_some_and(|(_, m)| *m == CodeMode::Editing);
    let mode_word = file.as_ref().map(|(_, mode)| match mode {
        CodeMode::Browsing => BROWSING_WORD,
        CodeMode::Reading => READING_WORD,
        CodeMode::Editing => EDITING_WORD,
    });
    let keys: Vec<(String, String)> = if editing {
        Vec::new()
    } else {
        bar.keys
            .iter()
            .map(|(k, d)| (sanitize_text(k).into_owned(), sanitize_text(d).into_owned()))
            .collect()
    };
    let plan = plan_map_code_bar(
        area.width,
        display_width(&node),
        file.as_ref().map_or(0, |(p, _)| display_width(p)),
        mode_word.map_or(0, display_width),
        counts_width(bar.counts),
        file.is_some(),
        &keys,
    );

    let mut pen = Pen::new(grid, area, theme.statusline_bg);
    let (fg, muted) = (theme.statusline_fg, theme.plugin_fg(PluginRole::Muted));
    let mut wrote = false;

    if plan.show_lead {
        pen.put(
            MAP_LEAD,
            theme.plugin_fg(PluginRole::Accent),
            CellModifiers::BOLD,
        );
        wrote = true;
    }
    if plan.node_cols > 0 {
        pen.put(
            &truncate_end(&node, plan.node_cols),
            fg,
            CellModifiers::BOLD,
        );
        wrote = true;
    }
    if plan.path_cols > 0
        && let Some((path, _)) = &file
    {
        if plan.node_cols > 0 {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        pen.put(
            &truncate_start(path, plan.path_cols),
            fg,
            CellModifiers::NONE,
        );
        wrote = true;
    }
    if let Some(word) = mode_word {
        if wrote {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        let color = if editing {
            theme.plugin_fg(PluginRole::Warn)
        } else {
            theme.plugin_fg(PluginRole::Info)
        };
        pen.put(word, color, CellModifiers::BOLD);
        wrote = true;
    }
    put_counts(&mut pen, bar.counts, theme, wrote);
    if !keys.is_empty() && plan.keys_mode != KeysMode::None {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        put_keys(&mut pen, &keys, plan.keys_mode, theme);
    }
}

/// Draws the keys of a tab, and what each does, in the first row of `area`.
pub fn render_key_bar(keys: &[(String, &str)], area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let mut pen = Pen::new(grid, area, theme.statusline_bg);
    pen.put(" ", theme.statusline_fg, CellModifiers::NONE);
    let owned = keys
        .iter()
        .map(|(key, does)| (key.clone(), (*does).to_owned()));
    let owned: Vec<_> = owned.collect();
    put_keys(&mut pen, &owned, KeysMode::DoubleSpace, theme);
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
#[path = "review_tests.rs"]
mod tests;
