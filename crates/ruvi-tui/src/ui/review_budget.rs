//! Pure horizontal-budgeting and grapheme-safe truncation helpers for the
//! review and map-code bars (WCAG 2.2 SC 1.4.10, Reflow).

use ruvi_core::review::{HunkDecision, ReviewSnapshot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::responsive::{BudgetItem, COMPACT_MAX_COLS, allocate_horizontal_budget};
use crate::ui::sanitize::sanitize_text;

use super::{
    ACCEPTED_GLYPH, DELETED_SUFFIX, ELLIPSIS, LEAD, MAP_LEAD, NOTE_PREFIX_WIDTH, PENDING_GLYPH,
    REASON_PREFIX, RECOMMENDED_SUFFIX, REJECTED_GLYPH, SEP_WIDTH, decision_word, layout_words,
};

const ELLIPSIS_WIDTH: usize = 1;
const MIN_PATH_COLS: usize = 10;
const MIN_TITLE_COLS: usize = 8;
const MIN_REASON_COLS: usize = 10;
const MIN_NOTE_COLS: usize = 10;

/// Display columns a sanitized string occupies when written by `Pen::put`.
pub(super) fn display_width(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// Display width of `✓a ✗r ·p` without any leading separator.
pub(super) fn counts_width((accepted, rejected, pending): (usize, usize, usize)) -> usize {
    display_width(&format!(
        "{ACCEPTED_GLYPH}{accepted} {REJECTED_GLYPH}{rejected} {PENDING_GLYPH}{pending}"
    ))
}

/// Truncates `text` from the end to at most `max_cols` display columns,
/// appending `…` when truncated.
pub(super) fn truncate_end(text: &str, max_cols: usize) -> String {
    if display_width(text) <= max_cols {
        return text.to_owned();
    }
    if max_cols == 0 {
        return String::new();
    }
    if max_cols <= ELLIPSIS_WIDTH {
        return ELLIPSIS.to_owned();
    }
    let limit = max_cols - ELLIPSIS_WIDTH;
    let (mut out, mut used) = (String::new(), 0);
    for g in text.graphemes(true) {
        let w = g.width();
        if w == 0 {
            continue;
        }
        if used + w > limit {
            break;
        }
        out.push_str(g);
        used += w;
    }
    out.push_str(ELLIPSIS);
    out
}

/// Truncates `text` from the start to at most `max_cols` display columns,
/// prepending `…` to preserve the trailing filename when truncated.
pub(super) fn truncate_start(text: &str, max_cols: usize) -> String {
    if display_width(text) <= max_cols {
        return text.to_owned();
    }
    if max_cols == 0 {
        return String::new();
    }
    if max_cols <= ELLIPSIS_WIDTH {
        return ELLIPSIS.to_owned();
    }
    let limit = max_cols - ELLIPSIS_WIDTH;
    let (mut kept, mut used) = (Vec::new(), 0);
    for g in text.graphemes(true).rev() {
        let w = g.width();
        if w == 0 {
            continue;
        }
        if used + w > limit {
            break;
        }
        kept.push(g);
        used += w;
    }
    let mut out = String::from(ELLIPSIS);
    for g in kept.into_iter().rev() {
        out.push_str(g);
    }
    out
}

/// Splits `remaining` columns fairly between two expandable fields needing
/// `need_a` and `need_b` extra columns, returning `(extra_a, extra_b, leftover)`.
const fn distribute_extra(remaining: usize, need_a: usize, need_b: usize) -> (usize, usize, usize) {
    let half = remaining / 2;
    let mut a = if need_a < half { need_a } else { half };
    let mut b = if need_b < remaining - a {
        need_b
    } else {
        remaining - a
    };
    let rem = remaining - a - b;
    let more_a = if need_a - a < rem { need_a - a } else { rem };
    a += more_a;
    let rem = rem - more_a;
    let more_b = if need_b - b < rem { need_b - b } else { rem };
    b += more_b;
    (a, b, rem - more_b)
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "plan flags map directly to budgeted bar segments"
)]
pub(super) struct ReviewBarPlan {
    pub(super) show_lead: bool,
    pub(super) title_cols: usize,
    pub(super) path_cols: usize,
    pub(super) show_deleted: bool,
    pub(super) show_position: bool,
    pub(super) show_hunk: bool,
    pub(super) reason_cols: usize,
    pub(super) show_counts: bool,
    pub(super) show_layout: bool,
    pub(super) show_recommended: bool,
    pub(super) note_cols: usize,
}

pub(super) struct ReviewBarText {
    pub(super) title: String,
    pub(super) path: String,
    pub(super) deletes: bool,
    pub(super) position: String,
    pub(super) hunk_prefix: String,
    pub(super) decision: Option<HunkDecision>,
    pub(super) reason: Option<String>,
    pub(super) counts: (usize, usize, usize),
    pub(super) layout: &'static str,
    pub(super) recommended: bool,
    pub(super) note: Option<String>,
}

impl ReviewBarText {
    pub(super) fn from_snapshot(snapshot: &ReviewSnapshot) -> Self {
        let mut text = Self {
            title: sanitize_text(&snapshot.title).into_owned(),
            path: String::new(),
            deletes: false,
            position: String::new(),
            hunk_prefix: String::new(),
            decision: None,
            reason: None,
            counts: snapshot.files.iter().fold((0, 0, 0), |acc, f| {
                (acc.0 + f.counts.0, acc.1 + f.counts.1, acc.2 + f.counts.2)
            }),
            layout: layout_words(snapshot.layout),
            recommended: snapshot.recommended,
            note: snapshot
                .note
                .as_deref()
                .map(|n| sanitize_text(n).into_owned()),
        };
        if let Some(file) = snapshot.files.get(snapshot.active_file) {
            text.path = sanitize_text(&file.path.display().to_string()).into_owned();
            text.deletes = file.deletes;
            text.position = format!(" ({}/{})", snapshot.active_file + 1, snapshot.files.len());
            if let Some(decision) = snapshot.active_decision {
                let total = file.counts.0 + file.counts.1 + file.counts.2;
                text.hunk_prefix = format!("hunk {}/{total} ", snapshot.active_hunk + 1);
                text.decision = Some(decision);
                text.reason = snapshot
                    .active_reason
                    .as_deref()
                    .map(|r| sanitize_text(r).into_owned());
            }
        }
        text
    }

    fn budget_items(
        &self,
        has_file: bool,
        has_decision: bool,
        (path_min, title_min, reason_min, note_min): (usize, usize, usize, usize),
    ) -> [BudgetItem; 11] {
        let hunk_w = self.decision.map_or(0, |d| {
            display_width(&self.hunk_prefix) + display_width(decision_word(d))
        });
        [
            BudgetItem::new(
                0,
                usize::from(has_decision) * (hunk_w + usize::from(has_file) * SEP_WIDTH),
            ),
            BudgetItem::new(
                0,
                counts_width(self.counts) + usize::from(has_file || has_decision) * SEP_WIDTH,
            ),
            BudgetItem::new(1, usize::from(self.deletes) * display_width(DELETED_SUFFIX)),
            BudgetItem::new(1, display_width(&self.position)),
            BudgetItem::new(2, path_min),
            BudgetItem::new(2, display_width(LEAD)),
            BudgetItem::new(
                2,
                if title_min > 0 {
                    title_min + SEP_WIDTH
                } else {
                    0
                },
            ),
            BudgetItem::new(
                3,
                if reason_min > 0 {
                    REASON_PREFIX.len() + reason_min
                } else {
                    0
                },
            ),
            BudgetItem::new(4, SEP_WIDTH + display_width(self.layout)),
            BudgetItem::new(
                5,
                usize::from(self.recommended) * display_width(RECOMMENDED_SUFFIX),
            ),
            BudgetItem::new(
                6,
                if note_min > 0 {
                    SEP_WIDTH + NOTE_PREFIX_WIDTH + note_min
                } else {
                    0
                },
            ),
        ]
    }

    pub(super) fn plan(&self, usable_width: usize) -> ReviewBarPlan {
        let (has_file, has_decision) = (!self.position.is_empty(), self.decision.is_some());
        let (title_w, path_w) = (display_width(&self.title), display_width(&self.path));
        let reason_w = self.reason.as_deref().map_or(0, display_width);
        let note_w = self.note.as_deref().map_or(0, display_width);
        let (path_min, title_min) = (path_w.min(MIN_PATH_COLS), title_w.min(MIN_TITLE_COLS));
        let (reason_min, note_min) = (reason_w.min(MIN_REASON_COLS), note_w.min(MIN_NOTE_COLS));

        let items = self.budget_items(
            has_file,
            has_decision,
            (path_min, title_min, reason_min, note_min),
        );
        let (fits, mut rem) = allocate_horizontal_budget(&items, usable_width);
        let [
            hunk_f,
            counts_f,
            del_f,
            pos_f,
            path_f,
            lead_f,
            title_f,
            reason_f,
            layout_f,
            rec_f,
            note_f,
        ] = fits;

        if (has_decision && !hunk_f) || !counts_f {
            return ReviewBarPlan {
                show_lead: false,
                title_cols: 0,
                path_cols: 0,
                show_deleted: false,
                show_position: false,
                show_hunk: has_decision,
                reason_cols: 0,
                show_counts: true,
                show_layout: false,
                show_recommended: false,
                note_cols: 0,
            };
        }

        let mut path_cols = if path_f { path_min } else { 0 };
        let mut title_cols = if title_f { title_min } else { 0 };
        let mut reason_cols = if reason_f { reason_min } else { 0 };
        let mut note_cols = if note_f { note_min } else { 0 };

        let (extra_path, extra_title, leftover) = distribute_extra(
            rem,
            if path_cols > 0 { path_w - path_cols } else { 0 },
            if title_cols > 0 {
                title_w - title_cols
            } else {
                0
            },
        );
        path_cols += extra_path;
        title_cols += extra_title;
        rem = leftover;

        if reason_cols > 0 {
            let extra = rem.min(reason_w - reason_cols);
            reason_cols += extra;
            rem -= extra;
        }
        if note_cols > 0 {
            note_cols += rem.min(note_w - note_cols);
        }

        ReviewBarPlan {
            show_lead: lead_f && (title_cols > 0 || path_cols > 0),
            title_cols,
            path_cols,
            show_deleted: self.deletes && del_f,
            show_position: has_file && pos_f,
            show_hunk: has_decision && hunk_f,
            reason_cols,
            show_counts: counts_f,
            show_layout: layout_f,
            show_recommended: layout_f && self.recommended && rec_f,
            note_cols,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeysMode {
    None,
    DoubleSpace,
    SingleSpace,
    KeyOnly,
}

fn keys_width(keys: &[(String, String)], mode: KeysMode) -> usize {
    if keys.is_empty() || mode == KeysMode::None {
        return 0;
    }
    let gap = usize::from(mode == KeysMode::DoubleSpace) + 1;
    keys.iter().enumerate().fold(0, |acc, (idx, (key, does))| {
        let label = if mode == KeysMode::KeyOnly {
            0
        } else {
            1 + display_width(does)
        };
        acc + usize::from(idx > 0) * gap + display_width(key) + label
    })
}

fn choose_keys_mode(
    keys: &[(String, String)],
    area_width: u16,
    usable_width: usize,
    base_priority_w: usize,
    full_non_key_w: usize,
) -> KeysMode {
    if keys.is_empty() {
        return KeysMode::None;
    }
    if full_non_key_w + SEP_WIDTH + keys_width(keys, KeysMode::DoubleSpace) <= usable_width {
        return KeysMode::DoubleSpace;
    }
    if base_priority_w + SEP_WIDTH + keys_width(keys, KeysMode::SingleSpace) <= usable_width {
        return KeysMode::SingleSpace;
    }
    if area_width < COMPACT_MAX_COLS {
        return KeysMode::KeyOnly;
    }
    KeysMode::SingleSpace
}

pub(super) struct MapCodePlan {
    pub(super) show_lead: bool,
    pub(super) node_cols: usize,
    pub(super) path_cols: usize,
    pub(super) keys_mode: KeysMode,
}

pub(super) fn plan_map_code_bar(
    area_width: u16,
    node_w: usize,
    path_w: usize,
    mode_w: usize,
    counts_w: usize,
    has_file: bool,
    keys: &[(String, String)],
) -> MapCodePlan {
    let usable_width = usize::from(area_width).saturating_sub(1);
    let lead_w = display_width(MAP_LEAD);
    let base_priority_w = mode_w + usize::from(has_file) * SEP_WIDTH + counts_w;
    let full_non_key_w = lead_w
        + node_w
        + usize::from(node_w > 0) * SEP_WIDTH
        + path_w
        + usize::from(path_w > 0) * SEP_WIDTH
        + base_priority_w;
    let keys_mode = choose_keys_mode(
        keys,
        area_width,
        usable_width,
        base_priority_w,
        full_non_key_w,
    );
    let keys_w = keys_width(keys, keys_mode);
    let (path_min, node_min) = (path_w.min(MIN_PATH_COLS), node_w.min(MIN_TITLE_COLS));

    let items = [
        BudgetItem::new(0, mode_w),
        BudgetItem::new(0, counts_w + usize::from(has_file) * SEP_WIDTH),
        BudgetItem::new(0, if keys_w > 0 { SEP_WIDTH + keys_w } else { 0 }),
        BudgetItem::new(
            1,
            if path_min > 0 {
                SEP_WIDTH + path_min
            } else {
                0
            },
        ),
        BudgetItem::new(1, lead_w),
        BudgetItem::new(
            1,
            if node_min > 0 {
                SEP_WIDTH + node_min
            } else {
                0
            },
        ),
    ];
    let (fits, rem) = allocate_horizontal_budget(&items, usable_width);
    let [mode_f, counts_f, keys_f, path_f, lead_f, node_f] = fits;

    if (has_file && !mode_f) || !counts_f || (keys_w > 0 && !keys_f) {
        return MapCodePlan {
            show_lead: false,
            node_cols: 0,
            path_cols: 0,
            keys_mode,
        };
    }

    let mut path_cols = if path_f { path_min } else { 0 };
    let mut node_cols = if node_f { node_min } else { 0 };
    let (extra_p, extra_n, _) = distribute_extra(
        rem,
        if path_cols > 0 { path_w - path_cols } else { 0 },
        if node_cols > 0 { node_w - node_cols } else { 0 },
    );
    path_cols += extra_p;
    node_cols += extra_n;
    MapCodePlan {
        show_lead: lead_f && (node_cols > 0 || path_cols > 0),
        node_cols,
        path_cols,
        keys_mode,
    }
}
