//! Unit, property, and regression tests for sweep-line overlap resolution.

use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use proptest::prelude::*;
use ropey::Rope;

use super::highlights::{Found, resolve_overlaps};
use super::{
    GrammarRegistry, HighlightSpan, LanguageConfig, Syntax, install_package, read_manifest,
};

/// A capture `(start, end, pattern, capture)` of a node that ends with it.
const fn found((start, end, pattern, capture): (usize, usize, usize, u32)) -> Found {
    Found {
        start,
        end,
        priority: 0,
        node_len: end.saturating_sub(start),
        pattern,
        capture,
    }
}

fn resolve(captures: &[(usize, usize, usize, u32)]) -> Vec<HighlightSpan> {
    resolve_overlaps(captures.iter().copied().map(found).collect())
}

/// Reference painter: goes over the captures byte by byte, the winner last.
fn reference_resolve_overlaps(
    range: Range<usize>,
    mut found: Vec<(usize, usize, usize, u32)>,
) -> Vec<HighlightSpan> {
    found.sort_by(|a, b| (b.1 - b.0).cmp(&(a.1 - a.0)).then(a.2.cmp(&b.2)));
    let mut paint: Vec<Option<u32>> = vec![None; range.len()];
    for (start, end, _, capture) in found {
        paint[start - range.start..end - range.start].fill(Some(capture));
    }

    let mut spans: Vec<HighlightSpan> = Vec::new();
    for (offset, capture) in paint.into_iter().enumerate() {
        let Some(capture) = capture else { continue };
        let byte = range.start + offset;
        match spans.last_mut() {
            Some(last) if last.end_byte == byte && last.capture == capture => last.end_byte += 1,
            _ => spans.push(HighlightSpan {
                start_byte: byte,
                end_byte: byte + 1,
                capture,
            }),
        }
    }
    spans
}

fn json_config() -> Arc<LanguageConfig> {
    static JSON: OnceLock<(tempfile::TempDir, Arc<LanguageConfig>)> = OnceLock::new();
    JSON.get_or_init(|| {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
        let tmp = tempfile::tempdir().unwrap();
        let manifest = read_manifest(&fixture).unwrap();
        install_package(tmp.path(), &fixture, None, &manifest).unwrap();
        let config = GrammarRegistry::new(Some(tmp.path().to_path_buf()))
            .load("json")
            .unwrap();
        (tmp, config)
    })
    .1
    .clone()
}

#[test]
fn resolve_overlaps_empty_and_degenerate_inputs() {
    assert_eq!(resolve(&[]), Vec::new());
    assert_eq!(resolve(&[(5, 5, 0, 1), (8, 4, 0, 2)]), Vec::new());
}

#[test]
fn resolve_overlaps_nested_and_partial_overlaps() {
    let range = 0..20;
    let found = vec![
        (0, 16, 3, 1),  // outer
        (3, 9, 0, 2),   // inner nested (shorter -> wins despite the earlier pattern)
        (7, 14, 1, 3),  // partial overlap (len 7 > len 6 -> loses on [7, 9), wins on [9, 14))
        (16, 20, 3, 1), // adjacent to outer [14, 16) with same capture -> coalesces
    ];
    let expected = reference_resolve_overlaps(range, found.clone());
    assert_eq!(resolve(&found), expected);
    assert_eq!(
        expected,
        vec![
            HighlightSpan {
                start_byte: 0,
                end_byte: 3,
                capture: 1,
            },
            HighlightSpan {
                start_byte: 3,
                end_byte: 9,
                capture: 2,
            },
            HighlightSpan {
                start_byte: 9,
                end_byte: 14,
                capture: 3,
            },
            HighlightSpan {
                start_byte: 14,
                end_byte: 20,
                capture: 1,
            },
        ]
    );
}

#[test]
fn resolve_overlaps_equal_length_pattern_and_last_write_ties() {
    let range = 0..12;
    let found = vec![
        // Equal length (4), different pattern_index -> the later pattern wins.
        (0, 4, 2, 20),
        (0, 4, 1, 10),
        // Equal length (4), equal pattern_index -> later entry in `found` wins (last-write-wins).
        (6, 10, 3, 30),
        (6, 10, 3, 40),
        // Partial equal-length overlap with same pattern_index -> later entry wins on overlap.
        (8, 12, 3, 50),
    ];
    let expected = reference_resolve_overlaps(range, found.clone());
    assert_eq!(resolve(&found), expected);
    assert_eq!(
        expected,
        vec![
            HighlightSpan {
                start_byte: 0,
                end_byte: 4,
                capture: 20,
            },
            HighlightSpan {
                start_byte: 6,
                end_byte: 8,
                capture: 40,
            },
            HighlightSpan {
                start_byte: 8,
                end_byte: 12,
                capture: 50,
            },
        ]
    );
}

#[test]
fn resolve_overlaps_coalesces_adjacent_spans() {
    let captures = vec![(10, 18, 0, 1), (10, 15, 5, 2), (15, 20, 0, 2)];
    assert_eq!(
        resolve(&captures),
        vec![HighlightSpan {
            start_byte: 10,
            end_byte: 20,
            capture: 2,
        }]
    );
}

#[test]
fn a_node_cut_by_the_viewport_keeps_its_length() {
    // Both nodes cover all the bytes asked for: the smaller one is inside.
    let whole = |node_len, pattern, capture| Found {
        node_len,
        ..found((10, 20, pattern, capture))
    };
    let spans = resolve_overlaps(vec![whole(50, 0, 1), whole(90, 7, 2)]);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].capture, 1);
}

#[test]
fn priority_comes_before_the_smaller_node() {
    let low = Found {
        priority: -1,
        ..found((0, 2, 9, 1))
    };
    let spans = resolve_overlaps(vec![low, found((0, 8, 0, 2))]);
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].end_byte, spans[0].capture), (8, 2));
}

proptest! {
    #[test]
    fn sweep_line_matches_reference_painter(
        base in 0usize..64,
        len in 1usize..128,
        raw in prop::collection::vec((0usize..128, 1usize..64, 0usize..8, 0u32..8), 0..48),
    ) {
        let range = base..base + len;
        let found: Vec<(usize, usize, usize, u32)> = raw
            .into_iter()
            .filter_map(|(offset, width, pat, cap)| {
                let start = base + (offset % len);
                let end = (start + width).min(range.end);
                (start < end).then_some((start, end, pat, cap))
            })
            .collect();
        let expected = reference_resolve_overlaps(range, found.clone());
        let actual = resolve(&found);
        prop_assert_eq!(actual, expected);
    }
}

#[test]
fn one_mib_single_line_sparse_captures_stays_fast() {
    // 1 MiB single-line JSON string with a trailing number: very few captures over 1 MiB.
    let payload = "a".repeat(1024 * 1024);
    let text = format!("{{\"k\": \"{payload}\", \"n\": 42}}\n");
    let rope = Rope::from_str(&text);
    let mut syntax = Syntax::new(json_config()).unwrap();
    syntax.parse(&rope, Duration::from_secs(5)).unwrap();

    let started = Instant::now();
    let spans = syntax.highlights(&rope, 0..rope.len_bytes(), Duration::from_secs(5));
    let elapsed = started.elapsed();

    assert!(
        spans.iter().any(|s| {
            rope.byte_slice(s.start_byte..s.end_byte) == "42"
                && syntax.capture_name(s.capture) == "number"
        }),
        "expected trailing number capture in 1 MiB line"
    );
    assert!(
        elapsed < Duration::from_millis(100),
        "highlighting 1 MiB single line took {elapsed:?} (expected < 100ms)"
    );
}
