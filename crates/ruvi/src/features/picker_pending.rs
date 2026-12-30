//! The pending list: what waits for the user in the plugins, in the
//! picker's float.

use std::ops::Range;

use super::source::{DisplayState, PickerSource, Role, Row, Span, count_of};
use crate::external_plugins::PendingItem;
use crate::file_index::Ranker;
use crate::plugin::HostRequest;
use ruvi_tui::ui::KeyHint;

const PENDING_KEYS: &[KeyHint] = &[
    ("Enter", "open"),
    ("Ctrl-t", "map"),
    ("Ctrl-n/p", "move"),
    ("Esc", "close"),
];

/// What waits for the user.
pub(crate) struct PendingSource {
    items: Vec<PendingItem>,
    ranker: Ranker,
    /// Indices into `items`, best match first.
    hits: Vec<usize>,
}

impl PendingSource {
    pub(crate) fn new(items: Vec<PendingItem>) -> Self {
        Self {
            items,
            ranker: Ranker::new(),
            hits: Vec::new(),
        }
    }

    fn item(&self, index: usize) -> Option<&PendingItem> {
        self.items.get(*self.hits.get(index)?)
    }
}

impl PendingItem {
    fn request(&self, map: bool) -> HostRequest {
        HostRequest::OpenPending {
            target: self.target.clone(),
            map,
        }
    }
}

impl PickerSource for PendingSource {
    fn title(&self) -> &'static str {
        "Pending"
    }

    fn count(&self) -> String {
        count_of(self.hits.len(), self.items.len())
    }

    fn len(&self) -> usize {
        self.hits.len()
    }

    fn display_state(&self, query: &str) -> DisplayState {
        if self.items.is_empty() && query.is_empty() {
            DisplayState::Empty("No pending items")
        } else {
            DisplayState::Ready
        }
    }

    fn keys(&self) -> &'static [KeyHint<'static>] {
        PENDING_KEYS
    }

    /// Best first; all of them, in order, when the query is empty.
    fn filter(&mut self, query: &str) {
        let ranker = &mut self.ranker;
        let mut scored: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let line = format!("{} {} {}", p.kind, p.text, p.place);
                ranker.score(&line, query).map(|score| (score, i))
            })
            .collect();
        scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
        self.hits = scored.into_iter().map(|(_, i)| i).collect();
    }

    fn rows(&self, range: Range<usize>, _query: &str) -> Vec<Row<'_>> {
        self.hits
            .iter()
            .skip(range.start)
            .take(range.len())
            .filter_map(|&i| self.items.get(i))
            .map(|item| Row {
                severity: None,
                label: Some(Span::new(item.kind.as_str(), Role::Muted)),
                spans: vec![Span::new(item.text.as_str(), Role::Text)],
                right: Some(Span::new(item.place.as_str(), Role::Muted)),
            })
            .collect()
    }

    fn accept(&self, index: usize) -> Option<HostRequest> {
        Some(self.item(index)?.request(false))
    }

    /// Its card on the plugin's map.
    fn reveal(&self, index: usize) -> Option<HostRequest> {
        let item = self.item(index).filter(|item| item.on_map)?;
        Some(item.request(true))
    }
}
