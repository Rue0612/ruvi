//! The `highlights.scm` query of a grammar, and which of its captures colors a
//! byte (decision 0124).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use tree_sitter::{Language, Query, QueryError};

use super::queries::lua_match_as_match;
use super::syntax::HighlightSpan;
use crate::highlight::HighlightGroup;

/// The priority of a pattern that sets none, as in Neovim.
const DEFAULT_PRIORITY: i32 = 100;

/// Patterns that Ruvi adds after a grammar's own, by its repository, where its
/// `highlights.scm` gives a word the wrong color.
const ADDITIONS: [(&str, &str); 5] = [
    (
        "https://github.com/tree-sitter/tree-sitter-css",
        include_str!("additions/css.scm"),
    ),
    (
        "https://github.com/tree-sitter/tree-sitter-go",
        include_str!("additions/go.scm"),
    ),
    (
        "https://github.com/tree-sitter/tree-sitter-json",
        include_str!("additions/json.scm"),
    ),
    (
        "https://github.com/tree-sitter/tree-sitter-python",
        include_str!("additions/python.scm"),
    ),
    (
        "https://github.com/tree-sitter/tree-sitter-rust",
        include_str!("additions/rust.scm"),
    ),
];

/// Ruvi's own patterns for the grammar of the repository `url`.
pub(super) fn additions_for(url: &str) -> Option<&'static str> {
    ADDITIONS
        .iter()
        .find_map(|&(of, text)| (of == url).then_some(text))
}

/// A compiled `highlights.scm`.
#[derive(Debug)]
pub(super) struct Highlights {
    query: Query,
    /// `#set! priority` of each pattern.
    priorities: Vec<i32>,
    /// Whether each capture says something about color. Others only help a
    /// predicate (`@_name`) or mark text for a spell checker (`@spell`).
    colors: Vec<bool>,
    /// The highlight group of each capture.
    groups: Vec<Option<HighlightGroup>>,
}

impl Highlights {
    pub(super) fn new(language: &Language, source: &str) -> Result<Self, QueryError> {
        let query = Query::new(language, &lua_match_as_match(source))?;
        let priorities = (0..query.pattern_count())
            .map(|pattern| priority_of(&query, pattern))
            .collect();
        let names = query.capture_names();
        let colors = names.iter().map(|n| HighlightGroup::is_known(n)).collect();
        let groups = names
            .iter()
            .map(|n| HighlightGroup::from_capture(n))
            .collect();
        Ok(Self {
            query,
            priorities,
            colors,
            groups,
        })
    }

    pub(super) const fn query(&self) -> &Query {
        &self.query
    }

    pub(super) fn priority(&self, pattern: usize) -> i32 {
        self.priorities
            .get(pattern)
            .copied()
            .unwrap_or(DEFAULT_PRIORITY)
    }

    pub(super) fn group(&self, capture: u32) -> Option<HighlightGroup> {
        self.groups.get(capture as usize).copied().flatten()
    }

    pub(super) fn is_color(&self, capture: u32) -> bool {
        self.colors.get(capture as usize).copied().unwrap_or(false)
    }
}

fn priority_of(query: &Query, pattern: usize) -> i32 {
    query
        .property_settings(pattern)
        .iter()
        .find(|setting| setting.key.as_ref() == "priority" && setting.capture_id.is_none())
        .and_then(|setting| setting.value.as_deref()?.parse().ok())
        .unwrap_or(DEFAULT_PRIORITY)
}

/// A capture of the query, on the bytes that were asked for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) priority: i32,
    /// Length of the whole node, also where only a part of it was asked for.
    pub(super) node_len: usize,
    pub(super) pattern: usize,
    pub(super) capture: u32,
}

/// What decides between two captures: the pattern's priority, then the shorter
/// node, the later pattern, and the later capture.
type CapturePriority = (i32, Reverse<usize>, usize, usize);

/// Flattens overlapping captures into disjoint spans with a sweep line.
pub(super) fn resolve_overlaps(found: Vec<Found>) -> Vec<HighlightSpan> {
    if found.is_empty() {
        return Vec::new();
    }

    let mut starts: Vec<(usize, usize, CapturePriority, u32)> = Vec::with_capacity(found.len());
    let mut boundaries: Vec<usize> = Vec::with_capacity(found.len() * 2);
    for (order, one) in found.into_iter().enumerate() {
        let Found {
            start,
            end,
            capture,
            ..
        } = one;
        if start >= end {
            continue;
        }
        let priority = (one.priority, Reverse(one.node_len), one.pattern, order);
        starts.push((start, end, priority, capture));
        boundaries.push(start);
        boundaries.push(end);
    }
    if starts.is_empty() {
        return Vec::new();
    }

    starts.sort_unstable_by_key(|&(start, _, _, _)| start);
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut active: BinaryHeap<(CapturePriority, usize, u32)> = BinaryHeap::new();
    let mut spans: Vec<HighlightSpan> = Vec::new();
    let mut next_start = 0;

    for pair in boundaries.windows(2) {
        let seg_start = pair[0];
        let seg_end = pair[1];
        while next_start < starts.len() && starts[next_start].0 == seg_start {
            let (_, end, priority, capture) = starts[next_start];
            active.push((priority, end, capture));
            next_start += 1;
        }
        while active.peek().is_some_and(|&(_, end, _)| end <= seg_start) {
            active.pop();
        }
        if let Some(&(_, _, capture)) = active.peek() {
            match spans.last_mut() {
                Some(last) if last.end_byte == seg_start && last.capture == capture => {
                    last.end_byte = seg_end;
                }
                _ => spans.push(HighlightSpan {
                    start_byte: seg_start,
                    end_byte: seg_end,
                    capture,
                }),
            }
        }
    }
    spans
}
