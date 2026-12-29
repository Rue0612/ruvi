//! Asks the servers for the inlay hints of visible files and hands the answers
//! to the editor (`inlay_hints`, `<leader>uh`).

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use compact_str::CompactString;
use ruvi_core::coords::ByteIdx;
use ruvi_core::display_map::InlaySpan;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::inlay::{InlayReply, InlayRequest};
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};
use ruvi_protocols::lsp::sync::SyncCommand;

use super::sync::LspSync;

/// The command `<leader>uh` runs.
pub const TOGGLE_COMMAND: &str = "lsp.inlay_hints_toggle";

/// Extra lines requested above and below each visible viewport.
pub(crate) const OVERSCAN_LINES: usize = 50;

/// Delay after scrolling past the fetched overscan range before querying again.
pub(crate) const SCROLL_DEBOUNCE: Duration = Duration::from_millis(120);

/// Minimum interval between `$/progress`-triggered inlay hint refreshes.
pub(crate) const PROGRESS_COOLDOWN: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Eq)]
struct AskedBuffer {
    version: BufferVersion,
    /// Sorted, non-overlapping padded line ranges already requested for `version`.
    ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingScroll {
    version: BufferVersion,
    visible: Vec<Range<usize>>,
    since: Instant,
}

/// Tracks which viewport slices have been requested for each buffer.
#[derive(Debug)]
pub(super) struct HintRequests {
    asked: BTreeMap<BufferId, AskedBuffer>,
    pending_scroll: BTreeMap<BufferId, PendingScroll>,
    last_progress_refresh: Option<Instant>,
    progress_pending: bool,
    overscan: usize,
    scroll_debounce: Duration,
    progress_cooldown: Duration,
}

impl Default for HintRequests {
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

impl HintRequests {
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

impl LspSync {
    /// Asks about visible files whose text or viewport changed, and takes the
    /// hints off any buffer that no longer shows them. Returns whether the
    /// screen changed.
    pub(super) fn request_inlay_hints(
        &mut self,
        editor: &mut EditorState,
        typing: bool,
        now: Instant,
    ) -> bool {
        let mut changed = false;
        let ids: Vec<BufferId> = editor.buffer_ids().collect();
        for id in ids {
            if !editor.inlay_hints_wanted(id) {
                self.hints.asked.remove(&id);
                self.hints.pending_scroll.remove(&id);
                if let Some(buf) = editor.buffer(id)
                    && !buf.inlays().spans().is_empty()
                {
                    let version = buf.version();
                    changed |= editor.set_inlay_hints(id, version, Vec::new());
                }
            }
        }
        self.hints
            .asked
            .retain(|id, _| editor.buffer(*id).is_some());

        let visible = group_visible_ranges(editor);
        self.hints
            .pending_scroll
            .retain(|id, _| visible.contains_key(id));

        // Like diagnostics, hints wait until Insert mode ends.
        if typing {
            return changed;
        }

        self.hints.apply_progress_cooldown(&visible, now);

        for (id, visible_ranges) in visible {
            if !editor.inlay_hints_wanted(id) {
                continue;
            }
            let Some(buf) = editor.buffer(id) else {
                continue;
            };
            let Some(doc) = self.tracker.docs.get(&id) else {
                continue;
            };
            let version = buf.version();
            let line_count = buf.rope().len_lines();
            let to_request = self
                .hints
                .plan_ranges(id, version, line_count, visible_ranges, now);
            for lines in to_request {
                self.handle.send(SyncCommand::InlayHints(InlayRequest {
                    path: doc.path.clone(),
                    version,
                    text: buf.rope().clone(),
                    lines,
                }));
            }
        }
        changed
    }

    /// Merges an inlay hint answer for its queried slice onto its buffer.
    pub(super) fn finish_inlay_hints(
        &mut self,
        editor: &mut EditorState,
        reply: InlayReply,
    ) -> bool {
        let Some(hints) = reply.hints else {
            return false;
        };
        let Some((&id, _)) = self
            .tracker
            .docs
            .iter()
            .find(|(_, doc)| doc.path == reply.path)
        else {
            return false;
        };
        if !editor.inlay_hints_wanted(id) {
            return false;
        }
        let spans = hints
            .into_iter()
            .map(|hint| InlaySpan {
                pos: ByteIdx(hint.byte),
                text: CompactString::from(hint.text),
            })
            .collect();
        editor.merge_inlay_hints(id, reply.version, reply.byte_range, spans)
    }
}

#[cfg(test)]
#[path = "hints_tests.rs"]
mod tests;
