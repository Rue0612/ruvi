//! Which lines to ask the servers about, when the answer is only for what
//! shows: inlay hints and the colors of names.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::lines::LinesRequest;
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

use super::doc_tracker::DocTracker;

/// Extra lines requested above and below each visible viewport.
pub(super) const OVERSCAN_LINES: usize = 50;

/// Delay after scrolling past the fetched overscan range before querying again.
pub(super) const SCROLL_DEBOUNCE: Duration = Duration::from_millis(120);

/// Minimum interval between `$/progress`-triggered refreshes.
pub(super) const PROGRESS_COOLDOWN: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AskedBuffer {
    version: BufferVersion,
    /// Sorted, non-overlapping padded line ranges already requested for `version`.
    ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingScroll {
    version: BufferVersion,
    visible: Vec<Range<usize>>,
    since: Instant,
}

/// What was asked about the lines on the screen.
#[derive(Debug, Default)]
pub(super) struct Views {
    /// Inlay hints.
    pub(super) hints: ViewRequests,
    /// The colors of names.
    pub(super) colors: ViewRequests,
    /// Whether names take the colors that the servers say (`server_colors`).
    pub(super) colors_wanted: bool,
}

impl Views {
    /// Asks again about every visible file (servers changed or restarted).
    pub(super) fn forget(&mut self) {
        self.hints.forget();
        self.colors.forget();
    }

    pub(super) fn on_progress(&mut self, event: &ProgressEvent) {
        self.hints.on_progress(event);
        self.colors.on_progress(event);
    }

    /// Time until either is due.
    pub(super) fn next_wait(&self, typing: bool, now: Instant) -> Option<Duration> {
        let waits = [&self.hints, &self.colors].map(|asked| asked.next_wait(typing, now));
        waits.into_iter().flatten().min()
    }
}

/// Tracks which viewport slices have been requested for each buffer.
#[derive(Debug)]
pub(super) struct ViewRequests {
    pub(super) asked: BTreeMap<BufferId, AskedBuffer>,
    pending_scroll: BTreeMap<BufferId, PendingScroll>,
    last_progress_refresh: Option<Instant>,
    progress_pending: bool,
    overscan: usize,
    pub(super) scroll_debounce: Duration,
    progress_cooldown: Duration,
}

impl Default for ViewRequests {
    fn default() -> Self {
        Self {
            asked: BTreeMap::new(),
            pending_scroll: BTreeMap::new(),
            last_progress_refresh: None,
            progress_pending: false,
            overscan: OVERSCAN_LINES,
            scroll_debounce: SCROLL_DEBOUNCE,
            progress_cooldown: PROGRESS_COOLDOWN,
        }
    }
}

impl ViewRequests {
    /// Asks again about every visible file (servers changed or restarted).
    pub(super) fn forget(&mut self) {
        self.asked.clear();
        self.pending_scroll.clear();
        self.last_progress_refresh = None;
        self.progress_pending = false;
    }

    pub(super) fn on_progress(&mut self, event: &ProgressEvent) {
        // Servers answer with little or nothing while they index; coalesce
        // completions so bursts of `$/progress` End events refresh at most
        // once per cooldown window for visible buffers only.
        if matches!(event.kind, ProgressKind::End { .. }) {
            self.progress_pending = true;
        }
    }

    /// Time until the next debounced scroll or coalesced progress refresh is due.
    pub(super) fn next_wait(&self, typing: bool, now: Instant) -> Option<Duration> {
        if typing {
            return None;
        }
        let scroll_wait = self
            .pending_scroll
            .values()
            .map(|pending| (pending.since + self.scroll_debounce).saturating_duration_since(now))
            .min();
        let progress_wait = self.progress_pending.then(|| {
            self.last_progress_refresh.map_or(Duration::ZERO, |last| {
                (last + self.progress_cooldown).saturating_duration_since(now)
            })
        });
        [scroll_wait, progress_wait].into_iter().flatten().min()
    }

    fn apply_progress_cooldown(
        &mut self,
        visible: &BTreeMap<BufferId, Vec<Range<usize>>>,
        now: Instant,
    ) {
        if !self.progress_pending {
            return;
        }
        let ready = self
            .last_progress_refresh
            .is_none_or(|last| now.saturating_duration_since(last) >= self.progress_cooldown);
        if !ready {
            return;
        }
        for id in visible.keys() {
            self.asked.remove(id);
            self.pending_scroll.remove(id);
        }
        self.last_progress_refresh = Some(now);
        self.progress_pending = false;
    }

    /// The lines to ask about now, for each visible file that `wanted` names:
    /// those whose text or viewport changed. Like diagnostics, they wait
    /// until Insert mode ends (`typing`).
    pub(super) fn due(
        &mut self,
        editor: &EditorState,
        tracker: &DocTracker,
        typing: bool,
        now: Instant,
        wanted: impl Fn(BufferId) -> bool,
    ) -> Vec<LinesRequest> {
        self.asked
            .retain(|id, _| editor.buffer(*id).is_some() && wanted(*id));
        let visible = group_visible_ranges(editor);
        self.pending_scroll
            .retain(|id, _| visible.contains_key(id) && wanted(*id));
        if typing {
            return Vec::new();
        }
        self.apply_progress_cooldown(&visible, now);

        let mut due = Vec::new();
        for (id, visible_ranges) in visible {
            let (Some(buf), Some(doc)) = (editor.buffer(id), tracker.docs.get(&id)) else {
                continue;
            };
            if !wanted(id) {
                continue;
            }
            let (version, rope) = (buf.version(), buf.rope());
            let ranges = self.plan_ranges(id, version, rope.len_lines(), visible_ranges, now);
            due.extend(ranges.into_iter().map(|lines| LinesRequest {
                path: doc.path.clone(),
                version,
                text: rope.clone(),
                lines,
            }));
        }
        due
    }

    fn plan_ranges(
        &mut self,
        id: BufferId,
        version: BufferVersion,
        line_count: usize,
        visible: Vec<Range<usize>>,
        now: Instant,
    ) -> Vec<Range<usize>> {
        let same_version = self
            .asked
            .get(&id)
            .is_some_and(|asked| asked.version == version);
        if !same_version {
            self.pending_scroll.remove(&id);
            let padded = pad_and_merge(&visible, line_count, self.overscan);
            self.asked.insert(
                id,
                AskedBuffer {
                    version,
                    ranges: padded.clone(),
                },
            );
            return padded;
        }

        let uncovered: Vec<Range<usize>> = {
            let asked_ranges = &self.asked[&id].ranges;
            visible
                .iter()
                .filter(|v| !is_covered(v, asked_ranges))
                .cloned()
                .collect()
        };
        if uncovered.is_empty() {
            self.pending_scroll.remove(&id);
            return Vec::new();
        }

        let ready = self.pending_scroll.get(&id).is_some_and(|pending| {
            pending.version == version
                && pending.visible == visible
                && now.saturating_duration_since(pending.since) >= self.scroll_debounce
        });
        if !ready {
            let keep_timer = self
                .pending_scroll
                .get(&id)
                .is_some_and(|p| p.version == version && p.visible == visible);
            if !keep_timer {
                self.pending_scroll.insert(
                    id,
                    PendingScroll {
                        version,
                        visible,
                        since: now,
                    },
                );
            }
            return Vec::new();
        }

        self.pending_scroll.remove(&id);
        let to_request = pad_and_merge(&uncovered, line_count, self.overscan);
        if let Some(asked) = self.asked.get_mut(&id) {
            let mut combined = asked.ranges.clone();
            combined.extend(to_request.iter().cloned());
            asked.ranges = merge_ranges(combined);
        }
        to_request
    }
}

fn pad_and_merge(ranges: &[Range<usize>], line_count: usize, overscan: usize) -> Vec<Range<usize>> {
    let padded = ranges
        .iter()
        .map(|r| {
            let start = r.start.saturating_sub(overscan);
            let end = r.end.saturating_add(overscan).min(line_count);
            start..end.max(start)
        })
        .collect();
    merge_ranges(padded)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => {
                last.end = last.end.max(range.end);
            }
            _ => merged.push(range),
        }
    }
    merged
}

fn is_covered(visible: &Range<usize>, asked: &[Range<usize>]) -> bool {
    asked
        .iter()
        .any(|a| a.start <= visible.start && visible.end <= a.end)
}

fn group_visible_ranges(editor: &EditorState) -> BTreeMap<BufferId, Vec<Range<usize>>> {
    let mut by_buffer: BTreeMap<BufferId, Vec<Range<usize>>> = BTreeMap::new();
    for (id, range) in editor.visible_buffer_ranges() {
        by_buffer.entry(id).or_default().push(range);
    }
    for ranges in by_buffer.values_mut() {
        ranges.sort_by_key(|r| (r.start, r.end));
    }
    by_buffer
}

#[cfg(test)]
#[path = "view_requests_tests.rs"]
mod tests;
