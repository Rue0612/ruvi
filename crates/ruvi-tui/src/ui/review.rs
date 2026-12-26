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
use crate::ui::statusline::truncate_start;

const LEAD: &str = " Review: ";
const SEPARATOR: &str = " │ ";
const ACCEPTED_GLYPH: &str = "✓";
const REJECTED_GLYPH: &str = "✗";
const PENDING_GLYPH: &str = "·";
const NOTE_PREFIX: &str = "ℹ ";
const RECOMMENDED_SUFFIX: &str = " (recommended)";
const REASON_PREFIX: &str = ": ";
const HELP_HINT: &str = ":h review";
const ELLIPSIS: &str = "…";
const MIN_PATH_WIDTH: usize = 14;
const MAX_PATH_FLOOR: usize = 24;
const MIN_TRIMMED_PATH: usize = 6;
const MIN_TRIMMED_REASON: usize = 6;
const MIN_TRIMMED_NOTE: usize = 12;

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

/// Keeps the start of `text` within `max` columns, marking a cut with `…`.
fn truncate_end(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    if max == 1 {
        return ELLIPSIS.to_owned();
    }
    let limit = max - 1;
    let mut out = String::new();
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let w = grapheme.width();
        if used + w > limit {
            break;
        }
        out.push_str(grapheme);
        used += w;
    }
    out.push_str(ELLIPSIS);
    out
}

/// Segments selected for one row of the review bar within a column budget.
struct BarPlan {
    title: Option<String>,
    file_path: Option<String>,
    file_pos: Option<String>,
    hunk: Option<(String, HunkDecision, Option<String>)>,
    counts: (usize, usize, usize),
    layout: Option<(&'static str, bool)>,
    note: Option<String>,
    show_help_hint: bool,
}

fn plan_file_segment(
    snapshot: &ReviewSnapshot,
    remaining: &mut usize,
) -> (Option<(String, usize)>, Option<String>) {
    let Some(file) = snapshot.files.get(snapshot.active_file) else {
        return (None, None);
    };
    let raw_path = sanitize_text(&file.path.display().to_string()).into_owned();
    let full_w = raw_path.width();
    let name_w = file
        .path
        .file_name()
        .map_or(0, |n| sanitize_text(&n.to_string_lossy()).width());
    let floor = full_w.min(
        name_w
            .saturating_add(1)
            .clamp(MIN_PATH_WIDTH, MAX_PATH_FLOOR),
    );
    let pos = format!(" ({}/{})", snapshot.active_file + 1, snapshot.files.len());
    let pos_w = pos.width();
    let sep_w = SEPARATOR.width();

    if *remaining >= sep_w + floor + pos_w {
        *remaining -= sep_w + floor + pos_w;
        (Some((raw_path, floor)), Some(pos))
    } else if *remaining >= sep_w + full_w.min(MIN_TRIMMED_PATH) + pos_w {
        let alloc = (*remaining - sep_w - pos_w).min(full_w);
        *remaining -= sep_w + alloc + pos_w;
        (Some((raw_path, alloc)), Some(pos))
    } else if *remaining >= sep_w + full_w.min(MIN_TRIMMED_PATH) {
        let alloc = (*remaining - sep_w).min(full_w);
        *remaining -= sep_w + alloc;
        (Some((raw_path, alloc)), None)
    } else {
        (None, None)
    }
}

fn plan_reason(raw_reason: Option<&str>, remaining: &mut usize) -> Option<String> {
    let reason = sanitize_text(raw_reason?).into_owned();
    let prefix_w = REASON_PREFIX.width();
    let reason_w = reason.width();
    if *remaining >= prefix_w + reason_w {
        *remaining -= prefix_w + reason_w;
        Some(reason)
    } else if *remaining >= prefix_w + MIN_TRIMMED_REASON {
        let avail = *remaining - prefix_w;
        *remaining = 0;
        Some(truncate_end(&reason, avail))
    } else {
        None
    }
}

fn plan_review_bar(snapshot: &ReviewSnapshot, width: usize) -> BarPlan {
    let sep_w = SEPARATOR.width();
    let counts = snapshot.files.iter().fold((0, 0, 0), |acc, f| {
        (acc.0 + f.counts.0, acc.1 + f.counts.1, acc.2 + f.counts.2)
    });
    let counts_w = format!(
        "{ACCEPTED_GLYPH}{} {REJECTED_GLYPH}{} {PENDING_GLYPH}{}",
        counts.0, counts.1, counts.2
    )
    .width();

    // Tier 1 (critical): active hunk position + decision, and aggregate counts.
    let hunk_core = snapshot.files.get(snapshot.active_file).and_then(|file| {
        let decision = snapshot.active_decision?;
        let total = file.counts.0 + file.counts.1 + file.counts.2;
        Some((
            format!("hunk {}/{total} ", snapshot.active_hunk + 1),
            decision,
        ))
    });
    let hunk_w = hunk_core.as_ref().map_or(0, |(prefix, d)| {
        prefix.width() + decision_word(*d).width() + sep_w
    });
    let mut remaining = width.saturating_sub(1 + hunk_w + counts_w);

    // Tier 2: start-truncated file path floor + file position.
    let (mut file_alloc, file_pos) = plan_file_segment(snapshot, &mut remaining);

    // Tier 3: rejection reason on the active hunk.
    let hunk = hunk_core.map(|(prefix, decision)| {
        let reason = plan_reason(snapshot.active_reason.as_deref(), &mut remaining);
        (prefix, decision, reason)
    });

    // Tier 4: diff layout name.
    let layout_text = layout_words(snapshot.layout);
    let mut layout = (remaining >= sep_w + layout_text.width()).then(|| {
        remaining -= sep_w + layout_text.width();
        (layout_text, false)
    });

    // Tier 5: review title (replaces the 1-column leading space with `LEAD`).
    let clean_title = sanitize_text(&snapshot.title).into_owned();
    let title_cost = LEAD.width().saturating_sub(1) + clean_title.width() + sep_w;
    let title = (!clean_title.is_empty() && remaining >= title_cost).then(|| {
        remaining -= title_cost;
        clean_title
    });

    // Tier 6: `(recommended)` suffix.
    if snapshot.recommended
        && let Some((_, ref mut rec)) = layout
        && remaining >= RECOMMENDED_SUFFIX.width()
    {
        *rec = true;
        remaining -= RECOMMENDED_SUFFIX.width();
    }

    // Tier 7: full agent note when it fits intact.
    let clean_note = snapshot
        .note
        .as_deref()
        .map(|n| sanitize_text(n).into_owned());
    let note_prefix_w = sep_w + NOTE_PREFIX.width();
    let mut note = clean_note.as_ref().and_then(|text| {
        let cost = note_prefix_w + text.width();
        (remaining >= cost).then(|| {
            remaining -= cost;
            text.clone()
        })
    });

    // Tier 8: compact discoverability hint.
    let hint_cost = sep_w + HELP_HINT.width();
    let show_help_hint = remaining >= hint_cost;
    if show_help_hint {
        remaining -= hint_cost;
    }

    // Tier 8b: trimmed agent note when it did not fit in full.
    if note.is_none()
        && let Some(text) = clean_note
        && remaining >= note_prefix_w + MIN_TRIMMED_NOTE
    {
        let avail = remaining - note_prefix_w;
        remaining = 0;
        note = Some(truncate_end(&text, avail));
    }

    // Tier 9: expand truncated file path with any leftover budget.
    let file_path = file_alloc.take().map(|(raw, mut alloc)| {
        let extra = remaining.min(raw.width().saturating_sub(alloc));
        alloc += extra;
        truncate_start(&raw, alloc)
    });

    BarPlan {
        title,
        file_path,
        file_pos,
        hunk,
        counts,
        layout,
        note,
        show_help_hint,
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
    let plan = plan_review_bar(snapshot, usize::from(area.width));
    let mut pen = Pen::new(grid, area, theme.statusline_bg);
    let (fg, muted) = (theme.statusline_fg, theme.plugin_fg(PluginRole::Muted));
    let mut wrote = false;

    if let Some(title) = &plan.title {
        pen.put(
            LEAD,
            theme.plugin_fg(PluginRole::Accent),
            CellModifiers::BOLD,
        );
        pen.put(title, fg, CellModifiers::BOLD);
        wrote = true;
    } else {
        pen.put(" ", fg, CellModifiers::NONE);
    }

    if let Some(path) = &plan.file_path {
        if wrote {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        pen.put(path, fg, CellModifiers::NONE);
        if let Some(pos) = &plan.file_pos {
            pen.put(pos, muted, CellModifiers::NONE);
        }
        wrote = true;
    }

    if let Some((hunk, decision, reason)) = &plan.hunk {
        if wrote {
            pen.put(SEPARATOR, muted, CellModifiers::NONE);
        }
        pen.put(hunk, fg, CellModifiers::NONE);
        pen.put(
            decision_word(*decision),
            decision_fg(*decision, theme),
            CellModifiers::BOLD,
        );
        if let Some(reason) = reason {
            pen.put(REASON_PREFIX, muted, CellModifiers::NONE);
            pen.put(reason, fg, CellModifiers::NONE);
        }
        wrote = true;
    }

    if wrote {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
    }
    let (accepted, rejected, pending) = plan.counts;
    pen.put(
        &format!("{ACCEPTED_GLYPH}{accepted} "),
        theme.plugin_fg(PluginRole::Ok),
        CellModifiers::NONE,
    );
    pen.put(
        &format!("{REJECTED_GLYPH}{rejected} "),
        theme.plugin_fg(PluginRole::Error),
        CellModifiers::NONE,
    );
    pen.put(
        &format!("{PENDING_GLYPH}{pending}"),
        muted,
        CellModifiers::NONE,
    );

    if let Some((layout_text, recommended)) = plan.layout {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        pen.put(layout_text, fg, CellModifiers::NONE);
        if recommended {
            pen.put(RECOMMENDED_SUFFIX, muted, CellModifiers::NONE);
        }
    }

    if let Some(note) = &plan.note {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        pen.put(
            NOTE_PREFIX,
            theme.plugin_fg(PluginRole::Info),
            CellModifiers::BOLD,
        );
        pen.put(note, fg, CellModifiers::NONE);
    }

    if plan.show_help_hint {
        pen.put(SEPARATOR, muted, CellModifiers::NONE);
        pen.put(HELP_HINT, muted, CellModifiers::NONE);
    }
}

const MAP_LEAD: &str = " Map: ";
const BROWSING_WORD: &str = "browsing";
const EDITING_WORD: &str = "editing";

/// What the bar under a code node's code in the map tab shows.
#[derive(Clone, Copy, Debug)]
pub struct MapCodeBar<'a> {
    /// The node's title.
    pub node: &'a str,
    /// The node's file.
    pub path: &'a str,
    /// Whether the window shows the proposal to edit it, else the
    /// read-only copy to browse the map from.
    pub editing: bool,
}

/// Draws the bar under a code node's code in the map tab (decision 0031),
/// in the first row of `area`: the node, its file, and whether the code is
/// browsed or edited.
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
    pen.put(SEPARATOR, muted, CellModifiers::NONE);
    pen.put(&sanitize_text(bar.path), fg, CellModifiers::NONE);
    pen.put(SEPARATOR, muted, CellModifiers::NONE);
    let (word, color) = if bar.editing {
        (EDITING_WORD, theme.plugin_fg(PluginRole::Warn))
    } else {
        (BROWSING_WORD, theme.plugin_fg(PluginRole::Info))
    };
    pen.put(word, color, CellModifiers::BOLD);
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
            if self.col.saturating_add(width) > self.end {
                let last = self.end.saturating_sub(1);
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
