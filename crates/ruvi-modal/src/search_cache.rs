//! Versioned single-entry search cache and `O(log M)` match navigation.

use std::collections::BTreeMap;
use std::sync::Arc;

use regex::Regex;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{BufferId, SearchRows};
use ruvi_core::tx::BufferVersion;

use crate::actions::ModalError;
use crate::search::{
    SearchDirection, SearchError, SearchJump, SearchMatch, SearchOptions, compile_search_regex,
    find_all_matches, forward_effective_start, line_content_byte_len,
};

/// Sorted `(row, line_byte_start)` match coordinates for `O(log M)` statusline counts.
pub(crate) type MatchStarts = Vec<(BufferRow, usize)>;

/// Cached shared highlight map and sorted match start coordinates.
pub(crate) type CachedHighlights = (Arc<SearchRows>, Arc<MatchStarts>);

/// Shared projected highlights, sorted match start coordinates, and focused match.
pub(crate) type SharedSearchHighlights = (
    Arc<SearchRows>,
    Arc<MatchStarts>,
    Option<(BufferRow, usize, usize)>,
);

/// Instrumentation counters for [`crate::search::SearchEngine`] cache behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchCacheStats {
    /// Number of cache misses that compiled a regex and scanned the buffer.
    pub scans: u64,
    /// Number of cache hits that reused cached matches without rescanning.
    pub hits: u64,
    /// Number of highlight projections computed from cached matches.
    pub projections: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchCacheKey {
    pub(crate) buffer_id: BufferId,
    pub(crate) version: BufferVersion,
    pub(crate) pattern: String,
    pub(crate) options: SearchOptions,
    pub(crate) force_ignorecase_only: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchCacheEntry {
    pub(crate) key: SearchCacheKey,
    #[expect(dead_code, reason = "cached alongside matches per design spec")]
    pub(crate) regex: Regex,
    pub(crate) matches: Vec<SearchMatch>,
    pub(crate) highlights: Option<CachedHighlights>,
}

/// Single-entry cache keyed by buffer ID, version, pattern, options, and case override.
#[derive(Clone, Debug, Default)]
pub(crate) struct SearchCache {
    entry: Option<SearchCacheEntry>,
    stats: SearchCacheStats,
}

impl SearchCache {
    pub(crate) const fn new() -> Self {
        Self {
            entry: None,
            stats: SearchCacheStats {
                scans: 0,
                hits: 0,
                projections: 0,
            },
        }
    }

    pub(crate) const fn stats(&self) -> SearchCacheStats {
        self.stats
    }

    pub(crate) fn clear_highlights(&mut self) {
        if let Some(entry) = &mut self.entry {
            entry.highlights = None;
        }
    }

    /// Returns the cached entry matching `(buffer_id, buf.version(), pattern, options, force_ic)`,
    /// compiling the regex and scanning `buf` only on a cache miss.
    pub(crate) fn ensure_entry(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        pattern: &str,
        options: SearchOptions,
        force_ignorecase_only: bool,
    ) -> Result<&mut SearchCacheEntry, ModalError> {
        let version = buf.version();
        let is_hit = self.entry.as_ref().is_some_and(|e| {
            e.key.buffer_id == buffer_id
                && e.key.version == version
                && e.key.options == options
                && e.key.force_ignorecase_only == force_ignorecase_only
                && e.key.pattern == pattern
        });

        if is_hit {
            self.stats.hits += 1;
        } else {
            let regex = compile_search_regex(pattern, options, force_ignorecase_only)?;
            let matches = find_all_matches(buf, &regex);
            self.stats.scans += 1;
            self.entry = Some(SearchCacheEntry {
                key: SearchCacheKey {
                    buffer_id,
                    version,
                    pattern: pattern.to_owned(),
                    options,
                    force_ignorecase_only,
                },
                regex,
                matches,
                highlights: None,
            });
        }

        Ok(self.entry.as_mut().expect("cache entry just populated"))
    }

    /// Returns cached shared highlights for `(buffer_id, buf, pattern, options, force_ic)`,
    /// computing highlight projection at most once per cache entry.
    pub(crate) fn ensure_highlights(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        pattern: &str,
        options: SearchOptions,
        force_ignorecase_only: bool,
    ) -> Result<CachedHighlights, ModalError> {
        let _ = self.ensure_entry(buffer_id, buf, pattern, options, force_ignorecase_only)?;
        let entry = self.entry.as_mut().expect("cache entry just populated");
        if let Some((hl, starts)) = &entry.highlights {
            return Ok((Arc::clone(hl), Arc::clone(starts)));
        }
        let (hl, starts) = project_matches_with_starts(buf, &entry.matches);
        let hl = Arc::new(hl);
        let starts = Arc::new(starts);
        entry.highlights = Some((Arc::clone(&hl), Arc::clone(&starts)));
        self.stats.projections += 1;
        Ok((hl, starts))
    }
}

/// Projects `matches` into per-row byte spans and a sorted list of `(row, line_byte_start)`
/// coordinates in a single pass.
pub(crate) fn project_matches_with_starts(
    buf: &Buffer,
    matches: &[SearchMatch],
) -> (SearchRows, MatchStarts) {
    let rope = buf.rope();
    let mut per_row: SearchRows = BTreeMap::new();
    let mut starts: Vec<(BufferRow, usize)> = Vec::with_capacity(matches.len());

    for m in matches {
        if m.start_byte == m.end_byte {
            continue;
        }
        let match_len = m.end_byte - m.start_byte;
        if m.line_byte_end.saturating_sub(m.line_byte_start) == match_len {
            per_row
                .entry(m.row)
                .or_default()
                .push((m.line_byte_start, m.line_byte_end));
            starts.push((m.row, m.line_byte_start));
            continue;
        }
        let start_row = m.row.0;
        let end_byte_clamped = m.end_byte.min(rope.len_bytes());
        let end_row = if end_byte_clamped > m.start_byte {
            rope.byte_to_line(end_byte_clamped.saturating_sub(1))
        } else {
            start_row
        };

        for row in start_row..=end_row {
            let row_start_byte = rope.line_to_byte(row);
            let row_content_end = row_start_byte + line_content_byte_len(buf, row);
            let seg_start = m.start_byte.max(row_start_byte).min(row_content_end);
            let seg_end = m.end_byte.min(row_content_end).max(seg_start);
            if seg_end > seg_start {
                let rel_start = seg_start - row_start_byte;
                let rel_end = seg_end - row_start_byte;
                per_row
                    .entry(BufferRow(row))
                    .or_default()
                    .push((rel_start, rel_end));
                starts.push((BufferRow(row), rel_start));
            }
        }
    }

    (per_row, starts)
}

/// Binary-searches sorted `matches` for the `count`-th match relative to `from_byte`.
#[expect(clippy::too_many_arguments, reason = "internal search jump helper")]
pub(crate) fn find_next_in_matches(
    buf: &Buffer,
    matches: &[SearchMatch],
    display_pattern: &str,
    from_byte: usize,
    dir: SearchDirection,
    count: usize,
    wrapscan: bool,
    inclusive: bool,
) -> Result<SearchJump, SearchError> {
    if matches.is_empty() {
        return Err(SearchError::PatternNotFound(display_pattern.to_owned()));
    }

    let total = matches.len();
    let step = count.max(1);

    match dir {
        SearchDirection::Forward => {
            find_forward_in_matches(buf, matches, from_byte, step, total, wrapscan, inclusive)
        }
        SearchDirection::Backward => {
            find_backward_in_matches(matches, from_byte, step, total, wrapscan, inclusive)
        }
    }
}

fn find_forward_in_matches(
    buf: &Buffer,
    matches: &[SearchMatch],
    from_byte: usize,
    step: usize,
    total: usize,
    wrapscan: bool,
    inclusive: bool,
) -> Result<SearchJump, SearchError> {
    let idx = matches.partition_point(|m| {
        if inclusive {
            m.start_byte < from_byte
        } else {
            forward_effective_start(buf, m) <= from_byte
        }
    });

    if idx < total {
        let raw_target = idx + (step - 1);
        if raw_target < total {
            Ok(SearchJump {
                match_info: matches[raw_target],
                wrapped: false,
                match_index: raw_target,
                total_matches: total,
            })
        } else if wrapscan {
            let target = raw_target % total;
            Ok(SearchJump {
                match_info: matches[target],
                wrapped: true,
                match_index: target,
                total_matches: total,
            })
        } else {
            Err(SearchError::HitBottom)
        }
    } else if wrapscan {
        let target = (step - 1) % total;
        Ok(SearchJump {
            match_info: matches[target],
            wrapped: true,
            match_index: target,
            total_matches: total,
        })
    } else {
        Err(SearchError::HitBottom)
    }
}

fn find_backward_in_matches(
    matches: &[SearchMatch],
    from_byte: usize,
    step: usize,
    total: usize,
    wrapscan: bool,
    inclusive: bool,
) -> Result<SearchJump, SearchError> {
    let idx = matches.partition_point(|m| {
        if inclusive {
            m.start_byte <= from_byte
        } else {
            m.start_byte < from_byte
        }
    });

    if let Some(end_idx) = idx.checked_sub(1) {
        if end_idx + 1 >= step {
            let target = end_idx + 1 - step;
            Ok(SearchJump {
                match_info: matches[target],
                wrapped: false,
                match_index: target,
                total_matches: total,
            })
        } else if wrapscan {
            let back_past_zero = step - (end_idx + 1);
            let rem = back_past_zero % total;
            let target = if rem == 0 { 0 } else { total - rem };
            Ok(SearchJump {
                match_info: matches[target],
                wrapped: true,
                match_index: target,
                total_matches: total,
            })
        } else {
            Err(SearchError::HitTop)
        }
    } else if wrapscan {
        let rem = step % total;
        let target = if rem == 0 { 0 } else { total - rem };
        Ok(SearchJump {
            match_info: matches[target],
            wrapped: true,
            match_index: target,
            total_matches: total,
        })
    } else {
        Err(SearchError::HitTop)
    }
}
