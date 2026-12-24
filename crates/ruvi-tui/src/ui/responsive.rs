//! Shared responsive layout and single-axis vertical scroll primitives
//! following WCAG 2.2 SC 1.4.10 Reflow and Technique SCR34.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Viewport width breakpoint below which compact/stacked layouts are used.
pub const COMPACT_MAX_COLS: u16 = 60;
/// Viewport width breakpoint at or above which full desktop layouts are used.
pub const WIDE_MIN_COLS: u16 = 120;

/// Coarse viewport width tier for adapting layouts without losing content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WidthTier {
    /// Narrow or high-zoom viewports (`< 60` columns).
    Compact,
    /// Medium split-pane viewports (`60..120` columns).
    Medium,
    /// Wide desktop viewports (`>= 120` columns).
    Wide,
}

impl WidthTier {
    /// Classifies `cols` into a responsive width tier.
    #[must_use]
    pub const fn for_cols(cols: u16) -> Self {
        if cols < COMPACT_MAX_COLS {
            Self::Compact
        } else if cols < WIDE_MIN_COLS {
            Self::Medium
        } else {
            Self::Wide
        }
    }

    /// Returns `true` when the viewport is in the narrow/compact tier.
    #[must_use]
    pub const fn is_compact(self) -> bool {
        matches!(self, Self::Compact)
    }

    /// Returns `true` when the viewport is in the wide desktop tier.
    #[must_use]
    pub const fn is_wide(self) -> bool {
        matches!(self, Self::Wide)
    }
}

/// One candidate horizontal segment competing for width on a single row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetItem {
    /// Priority rank: smaller values are kept first when space is tight.
    pub priority: u8,
    /// Display columns required to include this item.
    pub width: usize,
}

impl BudgetItem {
    /// Creates a budget item with `priority` and display `width`.
    #[must_use]
    pub const fn new(priority: u8, width: usize) -> Self {
        Self { priority, width }
    }
}

/// Selects which `items` fit within `total_width`, admitting lower `priority`
/// values first (ties broken by input order).
///
/// Returns `(selected, remaining_width)` where `selected[i]` is `true` iff
/// `items[i]` was admitted.
#[must_use]
pub fn allocate_horizontal_budget<const N: usize>(
    items: &[BudgetItem; N],
    total_width: usize,
) -> ([bool; N], usize) {
    let mut order: [usize; N] = std::array::from_fn(|i| i);
    order.sort_by_key(|&i| (items[i].priority, i));
    let mut selected = [false; N];
    let mut remaining = total_width;
    for idx in order {
        let width = items[idx].width;
        if width <= remaining {
            selected[idx] = true;
            remaining -= width;
        }
    }
    (selected, remaining)
}

/// A single-axis vertical scroll window over `total` logical rows inside a
/// viewport of `viewport` rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollWindow {
    /// First visible logical row (0-based).
    pub offset: usize,
    /// Number of visible logical rows (`<= viewport`, `<= total`).
    pub visible: usize,
    /// Total number of logical rows.
    pub total: usize,
}

impl ScrollWindow {
    /// Clamps `offset` into the valid range for `total` rows and `viewport` height.
    #[must_use]
    pub const fn clamped(offset: usize, total: usize, viewport: usize) -> Self {
        let visible = if total < viewport { total } else { viewport };
        let max_offset = total.saturating_sub(visible);
        let offset = if offset > max_offset {
            max_offset
        } else {
            offset
        };
        Self {
            offset,
            visible,
            total,
        }
    }

    /// Computes a scroll window that keeps the contiguous range
    /// `focus_start..focus_start + focus_len` visible, preferring minimal
    /// movement from `stored_offset`. If the focused range is taller than
    /// `viewport`, aligns the top of the window to `focus_start`.
    #[must_use]
    pub const fn following_range(
        stored_offset: usize,
        focus_start: usize,
        focus_len: usize,
        total: usize,
        viewport: usize,
    ) -> Self {
        let base = Self::clamped(stored_offset, total, viewport);
        if base.visible == 0 || total <= base.visible {
            return base;
        }
        let len = if focus_len == 0 { 1 } else { focus_len };
        let focus_end = focus_start.saturating_add(len);
        let mut offset = base.offset;
        if focus_start < offset {
            offset = focus_start;
        } else if focus_end > offset.saturating_add(base.visible) {
            let bottom_aligned = focus_end.saturating_sub(base.visible);
            offset = if bottom_aligned > focus_start {
                focus_start
            } else {
                bottom_aligned
            };
        }
        Self::clamped(offset, total, viewport)
    }

    /// Convenience wrapper for single-row items.
    #[must_use]
    pub const fn following_index(
        stored_offset: usize,
        selected: usize,
        total: usize,
        viewport: usize,
    ) -> Self {
        Self::following_range(stored_offset, selected, 1, total, viewport)
    }

    /// Returns `true` when there are more rows than fit in the viewport.
    #[must_use]
    pub const fn is_scrollable(self) -> bool {
        self.total > self.visible
    }

    /// Returns `true` when the last row is visible.
    #[must_use]
    pub const fn at_end(self) -> bool {
        self.offset.saturating_add(self.visible) >= self.total
    }
}

/// Splits `text` into lines at most `max` display columns wide, breaking at
/// spaces where possible and inside a word (such as a long path) where needed.
#[must_use]
pub fn wrap_text(text: &str, max: usize) -> Vec<String> {
    if max == 0 {
        return vec![text.to_owned()];
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let sep = usize::from(!line.is_empty());
        if !line.is_empty()
            && UnicodeWidthStr::width(line.as_str()) + sep + UnicodeWidthStr::width(word) > max
        {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            if !line.is_empty()
                && UnicodeWidthStr::width(line.as_str()) + UnicodeWidthStr::width(g) > max
            {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(g);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_tiers_follow_breakpoints() {
        assert_eq!(WidthTier::for_cols(20), WidthTier::Compact);
        assert_eq!(WidthTier::for_cols(59), WidthTier::Compact);
        assert_eq!(WidthTier::for_cols(60), WidthTier::Medium);
        assert_eq!(WidthTier::for_cols(119), WidthTier::Medium);
        assert_eq!(WidthTier::for_cols(120), WidthTier::Wide);
        assert!(WidthTier::for_cols(30).is_compact());
        assert!(WidthTier::for_cols(140).is_wide());
    }

    #[test]
    fn horizontal_budget_admits_by_priority_then_order() {
        let items = [
            BudgetItem {
                priority: 2,
                width: 8,
            },
            BudgetItem {
                priority: 0,
                width: 6,
            },
            BudgetItem {
                priority: 1,
                width: 5,
            },
            BudgetItem {
                priority: 1,
                width: 4,
            },
        ];
        let (picked, rem) = allocate_horizontal_budget(&items, 12);
        assert_eq!(picked, [false, true, true, false]);
        assert_eq!(rem, 1);

        let (picked, rem) = allocate_horizontal_budget(&items, 15);
        assert_eq!(picked, [false, true, true, true]);
        assert_eq!(rem, 0);
    }

    #[test]
    fn scroll_window_follows_single_and_multi_row_items() {
        let w = ScrollWindow::following_index(0, 5, 10, 4);
        assert_eq!(
            w,
            ScrollWindow {
                offset: 2,
                visible: 4,
                total: 10
            }
        );
        assert!(w.is_scrollable());
        assert!(!w.at_end());

        // Multi-row card taller than viewport aligns to top of card.
        let tall = ScrollWindow::following_range(0, 4, 6, 12, 3);
        assert_eq!(
            tall,
            ScrollWindow {
                offset: 4,
                visible: 3,
                total: 12
            }
        );

        // Multi-row card that fits aligns bottom when scrolled down.
        let card = ScrollWindow::following_range(0, 6, 3, 12, 5);
        assert_eq!(
            card,
            ScrollWindow {
                offset: 4,
                visible: 5,
                total: 12
            }
        );
    }

    #[test]
    fn wrap_text_breaks_on_spaces_and_inside_long_words() {
        assert_eq!(wrap_text("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap_text("", 10), [""]);
        let long = format!("/{}", "a".repeat(25));
        let wrapped = wrap_text(&long, 10);
        assert!(
            wrapped
                .iter()
                .all(|l| UnicodeWidthStr::width(l.as_str()) <= 10)
        );
        assert_eq!(wrapped.concat(), long);
    }
}
