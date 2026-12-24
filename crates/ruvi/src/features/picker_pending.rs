//! The pending list: what waits for the user in the plugins' chats, in the
//! picker's float.

use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::{Picker, Source};
use crate::external_plugins::PendingItem;
use crate::plugin::{HostRequest, PluginContext};

/// Columns of the kind, as wide as the longest one and a gap.
const KIND_COLS: usize = 14;
/// Blank columns between the text and the chat's name.
const CHAT_GAP: usize = 2;

impl Picker {
    /// Shows the picker over `items`, with an empty query.
    pub(crate) fn open_pending(&mut self, items: Vec<PendingItem>) {
        self.close();
        self.source = Source::Pending;
        self.pending = items;
        self.query.clear();
        self.open = true;
        self.refilter();
    }

    /// Indices of the items matching the query, best first; all of them, in
    /// order, when it is empty.
    pub(super) fn rank_pending(&mut self) -> Vec<usize> {
        let ranker = &mut self.ranker;
        let query = &self.query;
        let mut scored: Vec<(i32, usize)> = self
            .pending
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let line = format!("{} {} {}", p.kind, p.text, p.chat);
                ranker.score(&line, query).map(|score| (score, i))
            })
            .collect();
        scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
        scored.into_iter().map(|(_, i)| i).collect()
    }

    pub(super) fn open_selected_pending(&mut self, cx: &mut PluginContext<'_>) {
        let chosen = self
            .hits
            .get(self.selected)
            .and_then(|&i| self.pending.get(i));
        let Some((tab, block)) = chosen.map(|p| (p.tab, p.block)) else {
            return;
        };
        self.close();
        cx.request(HostRequest::OpenPending { tab, block });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_pending_rows(
        &self,
        grid: &mut CellGrid,
        theme: &UiTheme,
        (top, base_col): (u16, u16),
        inner_cols: usize,
        list_rows: usize,
        scroll: usize,
    ) {
        let items = self.hits.iter().skip(scroll).take(list_rows);
        for (vis, item) in items.filter_map(|&i| self.pending.get(i)).enumerate() {
            let row = top + 2 + u16::try_from(vis).unwrap_or(0);
            let bg = if scroll + vis == self.selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            for off in 0..inner_cols {
                let c = base_col + u16::try_from(off).unwrap_or(0);
                grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
            }
            let mut put = |from: usize, to: usize, text: &str, fg| {
                write_sanitized_graphemes(
                    grid,
                    row,
                    base_col,
                    from,
                    to,
                    text,
                    fg,
                    bg,
                    CellModifiers::NONE,
                );
            };
            // The chat's name sits at the right; the text is cut before it.
            let chat_at = inner_cols.saturating_sub(display_width(&item.chat));
            put(0, inner_cols, item.kind, theme.gutter_fg);
            put(
                KIND_COLS,
                chat_at.saturating_sub(CHAT_GAP),
                &item.text,
                theme.float_fg,
            );
            put(chat_at, inner_cols, &item.chat, theme.gutter_fg);
        }
    }
}
